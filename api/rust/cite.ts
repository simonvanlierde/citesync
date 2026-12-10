import { boundedBody, digest, type FetchOne, Problem } from "./transport";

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
const ENDPOINTS = {
  crossref: "https://api.crossref.org/works/",
  datacite: "https://api.datacite.org/dois/",
  openalex: "https://api.openalex.org/works/",
};
const FORMATS = ["bibtex", "ris", "csl-json", "cff", "codemeta"] as const;

export type CiteEngine = {
  cite(
    provider: string,
    identifier: string,
    source: string,
    bytes: Uint8Array,
    format: string,
    datacite?: Uint8Array,
  ): string;
  arxivLookupId(id: string, bytes: Uint8Array): string;
  identify(raw: string): string;
  openalexId(raw: string): string | undefined;
  openalexTarget(id: string, bytes: Uint8Array): string;
  openalexEvidence(id: string, bytes: Uint8Array, references: Uint8Array, selected: string): string;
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

type Identifier = { provider: "doi" | "arxiv" | "github" | "openalex"; value: string };

function providerAt(raw: string): Provider | undefined {
  const host = /^https:\/\/([^/?#]+)(?:[/?][^#]*)?$/.exec(raw)?.[1];
  return (host && HOSTS.get(host)) || undefined;
}

function encodeDoi(value: string): string {
  return encodeURIComponent(value).replace(/[!'()*]/g, (ch) => `%${ch.charCodeAt(0).toString(16).toUpperCase()}`);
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
  signal: AbortSignal,
  upstream: FetchOne,
  userAgent: string,
  engine: CiteEngine,
  version: string,
  mapping: { tag: string; commit: string; sha256: string },
  githubToken?: string,
): Promise<unknown> {
  if (typeof input.identifier !== "string") throw new Problem(400, "give a citation identifier");
  const query: Identifier | null = JSON.parse(engine.identify(input.identifier));
  if (!query)
    throw new Problem(400, "use a DOI, an arXiv ID or URL, a public GitHub repository URL, or an OpenAlex work ID");
  const format = Object.hasOwn(input, "format") ? input.format : "bibtex";
  if (typeof format !== "string" || !FORMATS.some((value) => value === format)) {
    throw new Problem(400, `choose a citation format: ${FORMATS.join(", ")}`);
  }
  const capture = Object.hasOwn(input, "capture") ? input.capture : false;
  const preferred = Object.hasOwn(input, "preferred") ? input.preferred : false;
  if (typeof capture !== "boolean" || typeof preferred !== "boolean") {
    throw new Problem(400, "capture and preferred must be true or false");
  }
  if (preferred && query.provider !== "github") throw new Problem(400, "preferred requires a GitHub repository URL");
  const evidenceId = typeof input.openalex === "string" ? engine.openalexId(input.openalex) : undefined;
  if (input.openalex != null && !evidenceId) {
    throw new Problem(400, "use an OpenAlex work ID such as W1234 or https://openalex.org/W1234");
  }
  const fromReplay = Object.hasOwn(input, "replay");
  if (fromReplay && capture) throw new Problem(400, "choose capture or replay, not both");

  const responses = fromReplay
    ? await replay(input.replay, mapping.sha256)
    : new Map<string, { row: Row; bytes: Uint8Array<ArrayBuffer> }>();
  let remaining = MAX_BYTES;
  async function get(provider: Provider, url: string) {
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
    return source.row.status === 200 ? source.bytes : undefined;
  }

  async function getOpenAlex(id: string, suffix = "") {
    const bytes = await get("openalex", ENDPOINTS.openalex + id + suffix);
    if (!bytes) throw new Problem(400, "no record at openalex");
    return bytes;
  }

  function compute(run: () => string): unknown {
    try {
      return JSON.parse(run());
    } catch (error) {
      throw new Problem(400, error instanceof Error ? error.message : "cannot read the citation metadata");
    }
  }

  let target = query;
  if (query.provider === "openalex") {
    const raw = await getOpenAlex(query.value);
    const resolved = compute(() => engine.openalexTarget(query.value, raw));
    if (
      !isObject(resolved) ||
      (resolved.provider !== "doi" && resolved.provider !== "arxiv") ||
      typeof resolved.value !== "string"
    ) {
      throw new Error("invalid OpenAlex target");
    }
    target = { provider: resolved.provider, value: resolved.value };
  }
  const identifier = target.value;
  let provider: string;
  let url: string;
  let bytes: Uint8Array | undefined;
  let datacite: Uint8Array | undefined;
  if (target.provider === "doi") {
    const encoded = encodeDoi(identifier);
    provider = "crossref";
    url = ENDPOINTS.crossref + encoded;
    bytes = await get("crossref", url);
    if (!bytes) {
      provider = "datacite";
      url = ENDPOINTS.datacite + encoded;
      bytes = await get("datacite", url);
    }
    if (!bytes) throw new Problem(400, `DOI '${identifier}': no record at Crossref or DataCite`);
  } else if (target.provider === "arxiv") {
    provider = "arxiv";
    url = `https://export.arxiv.org/api/query?id_list=${encodeDoi(identifier)}`;
    const atom = await get("arxiv", url);
    if (!atom) throw new Problem(400, "no record at arxiv");
    const id = compute(() => engine.arxivLookupId(identifier, atom));
    bytes = atom;
    if (typeof id !== "string") throw new Error("invalid arXiv identifier");
    const endpoint = ENDPOINTS.datacite + encodeDoi(`10.48550/arXiv.${id}`);
    try {
      datacite = await get("datacite", endpoint);
    } catch (error) {
      if (!(error instanceof Problem)) throw error;
      // Name boundaries are optional, including for captures made before enrichment.
    }
  } else {
    provider = preferred ? "github-preferred" : "github";
    const repo = `https://github.com/${identifier}`;
    const commits = `https://api.github.com/repos/${identifier}/commits?per_page=1`;
    const held = await get("github", commits);
    if (!held) throw new Problem(400, "no record at github");
    let history: unknown;
    try {
      history = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(held));
    } catch {
      throw new Problem(400, `${commits}: invalid JSON metadata`);
    }
    const rev = Array.isArray(history) ? history[0]?.sha : undefined;
    if (typeof rev !== "string" || !/^[0-9a-f]{40}$/.test(rev))
      throw new Problem(400, `${repo}: GitHub did not return a commit for the default branch`);
    const prefix = `https://raw.githubusercontent.com/${identifier}/${rev}`;
    url = `${prefix}/CITATION.cff`;
    bytes = await get("github", url);
    if (!bytes) {
      url = `${prefix}/codemeta.json`;
      bytes = await get("github", url);
    }
    if (!bytes) throw new Problem(400, `${repo} at ${rev}: no root CITATION.cff or codemeta.json`);
  }

  const citation = compute(() => engine.cite(provider, identifier, url, bytes, format, datacite));
  if (!isObject(citation) || !isObject(citation.work)) throw new Error("invalid citation result");
  let evidence: unknown;
  if (evidenceId) {
    const raw = await getOpenAlex(evidenceId);
    const references = await getOpenAlex(evidenceId, "/references");
    const selected = preferred ? citation.work.preferred : citation.work;
    evidence = compute(() => engine.openalexEvidence(evidenceId, raw, references, JSON.stringify(selected)));
  }
  const manifest = {
    schema_version: 1,
    mapping_sha256: mapping.sha256,
    responses: [...responses.values()].map(({ row }) => row),
  };
  return {
    schema_version: 1,
    tool: { name: "citesync", version },
    input: query,
    ...citation,
    selected: preferred ? "preferred" : "main",
    ...(evidence !== undefined && { openalex: evidence }),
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
