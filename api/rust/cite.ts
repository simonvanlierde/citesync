import { boundedBody, digest, type FetchOne, Problem } from "./transport";

const PROVIDERS = ["crossref", "datacite"] as const;
type Provider = (typeof PROVIDERS)[number];
const MAX_BYTES = 4_000_000;
const ENDPOINTS = { crossref: "https://api.crossref.org/works/", datacite: "https://api.datacite.org/dois/" };
const FORMATS = ["bibtex", "ris", "csl-json", "cff", "codemeta"] as const;

export type CiteEngine = (
  provider: string,
  identifier: string,
  source: string,
  bytes: Uint8Array,
  format: string,
) => string;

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

function doi(value: string): string | undefined {
  const cleaned = value.trim();
  const prefix = /^(?:(?:https?:\/\/)?(?:www\.)?(?:dx\.)?doi\.org\/|doi:\s*)/i.exec(cleaned);
  let name = cleaned;
  if (prefix) {
    const suffix = cleaned.slice(prefix[0].length);
    try {
      name = decodeURIComponent(
        prefix[0].toLowerCase().startsWith("doi:") ? suffix : suffix.split(/[?#]/, 1)[0],
      ).trim();
    } catch {
      return undefined;
    }
  }
  return /^10\.\d{4,9}\/[^\s\p{Cc}\p{Cs}]{1,300}$/u.test(name) ? name : undefined;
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

async function replay(
  supplied: unknown,
  hash: string,
  urls: Map<string, Provider>,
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
      !urls.has(raw.url) ||
      raw.provider !== urls.get(raw.url) ||
      responses.has(raw.url) ||
      (raw.status !== 200 && raw.status !== 404) ||
      typeof raw.retrieved_at !== "string" ||
      !/(?:Z|[+-]00:00)$/.test(raw.retrieved_at) ||
      !Number.isFinite(Date.parse(raw.retrieved_at)) ||
      typeof raw.sha256 !== "string" ||
      !/^[0-9a-f]{64}$/.test(raw.sha256)
    ) {
      throw new Problem(400, `citation capture has an invalid response at position ${index + 1}`);
    }
    const bytes = fromBase64(bundle.files[file], file);
    if ((await digest(bytes)) !== raw.sha256) throw new Problem(400, `citation capture checksum differs for ${file}`);
    const row: Row = {
      provider: urls.get(raw.url) as Provider,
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
): Promise<unknown> {
  if (typeof input.identifier !== "string") throw new Problem(400, "give a citation identifier");
  const identifier = doi(input.identifier);
  if (!identifier) throw new Problem(400, "the local Worker candidate supports DOI citations");
  const format = Object.hasOwn(input, "format") ? input.format : "bibtex";
  if (typeof format !== "string" || !FORMATS.some((value) => value === format)) {
    throw new Problem(400, `choose a citation format: ${FORMATS.join(", ")}`);
  }
  const capture = Object.hasOwn(input, "capture") ? input.capture : false;
  const preferred = Object.hasOwn(input, "preferred") ? input.preferred : false;
  if (typeof capture !== "boolean" || typeof preferred !== "boolean") {
    throw new Problem(400, "capture and preferred must be true or false");
  }
  if (preferred) throw new Problem(400, "preferred requires a GitHub repository URL");
  if (input.openalex != null) throw new Problem(400, "the local Worker candidate does not include OpenAlex evidence");
  const fromReplay = Object.hasOwn(input, "replay");
  if (fromReplay && capture) throw new Problem(400, "choose capture or replay, not both");

  const urls = new Map(PROVIDERS.map((provider) => [ENDPOINTS[provider] + encodeDoi(identifier), provider]));
  const responses = fromReplay
    ? await replay(input.replay, mapping.sha256, urls)
    : new Map<string, { row: Row; bytes: Uint8Array<ArrayBuffer> }>();
  let remaining = MAX_BYTES;
  for (const [url, provider] of urls) {
    let source = responses.get(url);
    if (!source) {
      if (fromReplay) throw new Problem(400, `citation capture lacks a response for ${provider}`);
      try {
        const response = await upstream(url, { redirect: "manual", signal, headers: { "user-agent": userAgent } });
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
        if (signal.reason?.name === "TimeoutError" || (error as Error)?.name === "TimeoutError") {
          throw new Problem(504, "the citation provider timed out");
        }
        throw new Problem(502, "the citation provider could not be reached");
      }
    }
    if (source.row.status === 404) continue;
    let citation: unknown;
    try {
      citation = JSON.parse(engine(provider, identifier, url, source.bytes, format));
    } catch (error) {
      throw new Problem(400, error instanceof Error ? error.message : "cannot read the citation metadata");
    }
    if (!isObject(citation)) throw new Error("invalid citation result");
    const manifest = {
      schema_version: 1,
      mapping_sha256: mapping.sha256,
      responses: [...responses.values()].map(({ row }) => row),
    };
    return {
      schema_version: 1,
      tool: { name: "citesync", version },
      input: { provider: "doi", value: identifier },
      ...citation,
      selected: "main",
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
  throw new Problem(400, `DOI '${identifier}': no record at Crossref or DataCite`);
}
