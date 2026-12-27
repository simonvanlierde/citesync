import { boundedBody, capCff, digest, type FetchOne, isCff, Problem } from "./transport";

type Provider = "crossref" | "datacite" | "arxiv" | "github" | "openalex";
const HOSTS = new Map<string, Provider>([
  ["api.crossref.org", "crossref"],
  ["api.datacite.org", "datacite"],
  ["export.arxiv.org", "arxiv"],
  ["api.github.com", "github"],
  ["raw.githubusercontent.com", "github"],
  ["api.openalex.org", "openalex"],
]);
const MAX_BYTES = 4_000_000;
// The engine holds a parsed response in Wasm memory, which never shrinks, at a cost per value rather than
// per byte: 4 MB of tiny values takes over 200 MB where an isolate has 128 MB. A Crossref record of 5,000 authors has about 70,000 marks.
const MAX_MARKS = 150_000;
// The part of the lookup deadline an optional response may use.
const OPTIONAL_SHARE = 0.3;
// Engine messages for a provider response it cannot read (crates/core/src/cite.rs, cite/openalex.rs and
// cite/resolve.rs). Fetched live, those are provider failures (502); from a replay they are the caller's input (400).
// A file in the cited repository is input too, so its messages, which can quote the file, are not matched.
const UNREADABLE =
  /invalid JSON|invalid Atom|unexpected XML declaration|expected a metadata object|is not (an object|a list|text or null)|contributor_roles\.id is missing|did not return a commit|response exceeds 4 MB/;

type Citation = { step(version: string): string; feed(url: string, bytes?: Uint8Array): void; free(): void };
export type CiteEngine = {
  citation(identifier: string, format: string, preferred: boolean, openalex?: string): Citation;
};

type Row = {
  provider: Provider;
  url: string;
  status: number;
  retrieved_at: string;
  sha256: string;
  file: string;
};

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function providerAt(raw: string): Provider | undefined {
  const host = /^https:\/\/([^/?#]+)(?:[/?][^#]*)?$/.exec(raw)?.[1];
  return (host && HOSTS.get(host)) || undefined;
}

// JSON punctuation and XML tags, which bound the number of values. Marks inside text count too.
function marks(bytes: Uint8Array): number {
  let count = 0;
  for (const byte of bytes) {
    if (byte === 0x2c || byte === 0x3a || byte === 0x3c || byte === 0x5b || byte === 0x7b) count += 1;
  }
  return count;
}

function asBase64(bytes: Uint8Array): string {
  let binary = "";
  for (let offset = 0; offset < bytes.length; offset += 8192) {
    binary += String.fromCharCode(...bytes.subarray(offset, offset + 8192));
  }
  return btoa(binary);
}

function fromBase64(encoded: unknown, file: string): Uint8Array<ArrayBuffer> {
  if (typeof encoded !== "string" || encoded.length > 4 * Math.ceil(MAX_BYTES / 3)) {
    throw new Problem(400, `${file}: expected a base64 citation response up to 4 MB`);
  }
  if (!/^[\da-z+/]*={0,2}$/i.test(encoded) || encoded.length % 4 !== 0)
    throw new Problem(400, "cannot read citation capture");
  try {
    const bytes = Uint8Array.from(atob(encoded), (ch) => ch.charCodeAt(0));
    if (bytes.length > MAX_BYTES) throw new Problem(400, `${file}: citation response exceeds 4 MB`);
    return bytes;
  } catch (error) {
    if (error instanceof Problem) throw error;
    throw new Problem(400, "cannot read citation capture");
  }
}

function capturedAt(value: unknown): value is string {
  if (
    typeof value !== "string" ||
    !/^[0-9]{4}-[0-9]{2}-[0-9]{2}[T ][0-9]{2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]{1,6})?(?:Z|[+-]00:00)$/.test(value)
  ) {
    return false;
  }
  const instant = new Date(value);
  // Date accepts calendar overflow and otherwise turns an invalid captured day into a different day.
  return Number.isFinite(instant.getTime()) && instant.toISOString().slice(0, 10) === value.slice(0, 10);
}

async function replay(
  supplied: unknown,
  hash: string,
): Promise<Map<string, { row: Row; bytes: Uint8Array<ArrayBuffer> }>> {
  const bundle = isObject(supplied) ? (supplied.capture ?? supplied) : null;
  if (!isObject(bundle) || !isObject(bundle.files) || !isObject(bundle.manifest)) {
    throw new Problem(400, "cannot read citation capture");
  }
  if (bundle.manifest.schema_version !== 1 || bundle.manifest.mapping_sha256 !== hash) {
    throw new Problem(400, "citation capture uses a different schema or mapping");
  }
  const rows = bundle.manifest.responses;
  if (!Array.isArray(rows) || rows.length > 10) throw new Problem(400, "citation capture has an invalid response list");
  const responses = new Map<string, { row: Row; bytes: Uint8Array<ArrayBuffer> }>();
  for (const [index, raw] of rows.entries()) {
    const file = `response-${index + 1}.bin`;
    if (
      !isObject(raw) ||
      Object.keys(raw).length !== 6 ||
      raw.file !== file ||
      typeof raw.url !== "string" ||
      !providerAt(raw.url) ||
      raw.provider !== providerAt(raw.url) ||
      responses.has(raw.url) ||
      (raw.status !== 200 && raw.status !== 404) ||
      !capturedAt(raw.retrieved_at) ||
      typeof raw.sha256 !== "string" ||
      !/^[0-9a-f]{64}$/.test(raw.sha256)
    ) {
      throw new Problem(400, `citation capture has an invalid response at position ${index + 1}`);
    }
    const bytes = fromBase64(bundle.files[file], file);
    if ((await digest(bytes)) !== raw.sha256) throw new Problem(400, `citation capture checksum differs for ${file}`);
    const row: Row = {
      provider: providerAt(raw.url) as Provider,
      url: raw.url,
      status: raw.status,
      retrieved_at: raw.retrieved_at,
      sha256: raw.sha256,
      file,
    };
    responses.set(raw.url, { row, bytes });
  }
  return responses;
}

export async function cite(
  input: Record<string, unknown>,
  caller: AbortSignal,
  upstream: FetchOne,
  userAgent: string,
  engine: CiteEngine,
  version: string,
  mapping: { tag: string; commit: string; sha256: string },
  timeoutMs: number,
  githubToken?: string,
): Promise<unknown> {
  if (typeof input.identifier !== "string") throw new Problem(400, "give a citation identifier");
  const format = Object.hasOwn(input, "format") ? input.format : "bibtex";
  const capture = Object.hasOwn(input, "capture") ? input.capture : false;
  const preferred = Object.hasOwn(input, "preferred") ? input.preferred : false;
  if (typeof capture !== "boolean" || typeof preferred !== "boolean") {
    throw new Problem(400, "capture and preferred must be true or false");
  }
  if (input.openalex != null && typeof input.openalex !== "string") {
    throw new Problem(400, "use an OpenAlex work ID such as W1234 or https://openalex.org/W1234");
  }
  const fromReplay = Object.hasOwn(input, "replay");
  if (fromReplay && capture) throw new Problem(400, "choose capture or replay, not both");

  const deadline = AbortSignal.any([caller, AbortSignal.timeout(timeoutMs)]);
  let run: Citation;
  try {
    // The engine checks the identifier, format, preferred and OpenAlex ID in that order.
    run = engine.citation(
      input.identifier,
      typeof format === "string" ? format : "",
      preferred,
      input.openalex ?? undefined,
    );
  } catch (error) {
    throw new Problem(400, error instanceof Error ? error.message : "cannot read the citation request");
  }
  let responses = new Map<string, { row: Row; bytes: Uint8Array<ArrayBuffer> }>();
  let remaining = MAX_BYTES;
  let marksLeft = MAX_MARKS;
  async function get(provider: Provider, url: string, signal: AbortSignal) {
    if (providerAt(url) !== provider) throw new Error("unexpected citation provider URL");
    let source = responses.get(url);
    if (!source) {
      if (fromReplay) throw new Problem(400, `citation capture lacks a response for ${provider}`);
      if (responses.size >= 10) throw new Problem(400, "citation lookup needs more than 10 responses");
      try {
        const headers: Record<string, string> = { "user-agent": userAgent };
        // Only https://api.github.com gets the token, not raw.githubusercontent.com. Redirects stay manual:
        // a followed redirect would carry the header on.
        const { protocol, hostname } = new URL(url);
        if (githubToken && protocol === "https:" && hostname === "api.github.com")
          headers.authorization = `Bearer ${githubToken}`;
        const response = await upstream(url, { redirect: "manual", signal, headers });
        const status = response.status;
        let bytes: Uint8Array<ArrayBuffer> | undefined;
        if (status === 200) {
          bytes = await boundedBody(response, remaining, signal);
          if (!bytes) throw new Problem(502, "citation provider responses exceed 4 MB in total");
          remaining -= bytes.length;
        } else {
          await response.body?.cancel();
          if (status === 301 || status === 308)
            throw new Problem(502, `${provider} reports the resource moved (HTTP ${status}); cite its current URL`);
          if (status !== 404) throw new Problem(502, `${provider} unavailable (HTTP ${status})`);
          bytes = new Uint8Array();
        }
        source = {
          row: {
            provider,
            url,
            status,
            retrieved_at: new Date().toISOString().replace(/\.\d{3}Z$/, "+00:00"),
            sha256: await digest(bytes),
            file: `response-${responses.size + 1}.bin`,
          },
          bytes,
        };
        responses.set(url, source);
      } catch (error) {
        if (error instanceof Problem) throw error;
        if (
          signal.reason?.name === "TimeoutError" ||
          (error as Error)?.name === "TimeoutError" ||
          (error as Error)?.name === "AbortError"
        ) {
          throw new Problem(504, "the citation provider timed out");
        }
        throw new Problem(502, "the citation provider could not be reached");
      }
    }
    if (source.row.status !== 200) return undefined;
    const used = marks(source.bytes);
    if (used > marksLeft) {
      throw new Problem(
        fromReplay ? 413 : 502,
        `the ${provider} response holds more values than the hosted limit allows`,
      );
    }
    marksLeft -= used;
    return source.bytes;
  }

  let report: Record<string, unknown>;
  try {
    if (fromReplay) responses = await replay(input.replay, mapping.sha256);
    let repositoryFile = false;
    for (;;) {
      let step: { fetch?: { provider: Provider; url: string; optional: boolean }; report?: Record<string, unknown> };
      try {
        step = JSON.parse(run.step(version));
      } catch (error) {
        const message = error instanceof Error ? error.message : "cannot read the citation metadata";
        throw new Problem(!fromReplay && !repositoryFile && UNREADABLE.test(message) ? 502 : 400, message);
      }
      if (step.report) {
        report = step.report;
        break;
      }
      if (!step.fetch) throw new Error("invalid citation step");
      const { provider, url, optional } = step.fetch;
      // The engine reads responses in order, so an error is about the last one it was fed.
      repositoryFile = new URL(url).hostname === "raw.githubusercontent.com";
      let bytes: Uint8Array | undefined;
      try {
        const signal = optional
          ? AbortSignal.any([deadline, AbortSignal.timeout(timeoutMs * OPTIONAL_SHARE)])
          : deadline;
        bytes = await get(provider, url, signal);
      } catch (error) {
        // Name boundaries are optional, including for captures made before enrichment.
        if (!optional || !(error instanceof Problem)) throw error;
      }
      // The repository CFF gets the same CPU cap as a linted one.
      if (bytes && provider === "github" && isCff(new URL(url).pathname)) capCff(bytes.length, fromReplay ? 413 : 502);
      run.feed(url, bytes);
    }
  } finally {
    run.free();
  }
  const manifest = {
    schema_version: 1,
    mapping_sha256: mapping.sha256,
    responses: [...responses.values()].map(({ row }) => row),
  };
  return {
    ...report,
    provenance: { ...manifest, mapping: { tag: mapping.tag, commit: mapping.commit } },
    ...(capture && {
      capture: {
        manifest,
        files: Object.fromEntries([...responses.values()].map(({ row, bytes }) => [row.file, asBase64(bytes)])),
      },
    }),
    errors: [],
  };
}
