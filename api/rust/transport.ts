export const LIMIT = 100_000;
export const TIMEOUT_MS = 10_000;
export const BASE = "/citesync/api/v1";
export const TOO_BIG = "the record is larger than 100 kB: run `citesync lint` on it locally";
// Linting a larger CITATION.cff can pass the 10 ms CPU limit of Workers Free. The CLI and Playground have no cap.
const CFF_LIMIT = 20_000;

const ACCEPT =
  "application/ld+json, application/json;q=0.9, application/yaml;q=0.8, application/toml;q=0.8, application/xml;q=0.8, text/plain;q=0.5";
const REDIRECT = new Set([301, 302, 303, 307, 308]);
const TYPES = new Set([
  "application/json",
  "application/ld+json",
  "text/plain",
  "application/toml",
  "text/toml",
  "text/x-toml",
  "application/yaml",
  "text/yaml",
  "application/x-yaml",
  "text/x-yaml",
  "application/xml",
  "text/xml",
]);
const PRIVATE_SUFFIXES = [".localhost", ".local", ".internal", ".home.arpa"];

const SOURCE_NAMES = new Set([
  "CITATION.cff",
  "codemeta.json",
  ".zenodo.json",
  "pyproject.toml",
  "Cargo.toml",
  "package.json",
  "typst.toml",
  "_extension.yml",
  "_extension.yaml",
  "PKG-INFO",
  "METADATA",
  "DESCRIPTION",
  "Project.toml",
  "JuliaProject.toml",
  "composer.json",
  "pom.xml",
  "ro-crate-metadata.json",
  "croissant.json",
]);

// Lowercase spellings the engine also reads (crates/core/src/format.rs aliases).
const ALIASES: Record<string, string> = { "citation.cff": "CITATION.cff", "dataset.codemeta.json": "codemeta.json" };

export class Problem extends Error {
  constructor(
    public readonly status: number,
    detail: string,
    public readonly headers?: Record<string, string>,
  ) {
    super(detail);
  }
}

export function media(type: string): string {
  return (type.split(";")[0] ?? "").trim().toLowerCase();
}

export function utf8(type: string): boolean {
  const match = /;\s*charset\s*=\s*"?([^";\s]*)/i.exec(type);
  return match == null || /^utf-?8$/i.test(match[1]);
}

export function isDocument(type: string, named: boolean, upstream = false): boolean {
  return (
    TYPES.has(type) ||
    (named && type === "application/octet-stream") ||
    (upstream && type !== "application/xhtml+xml" && /\+(json|xml)$/.test(type))
  );
}

export function decode(bytes: Uint8Array): string {
  return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
}

export async function digest(bytes: Uint8Array<ArrayBuffer>): Promise<string> {
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  return Array.from(hash, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export async function boundedBody(
  message: Request | Response,
  maximum: number,
  signal?: AbortSignal,
): Promise<Uint8Array<ArrayBuffer> | undefined> {
  const size = message.headers.get("content-length");
  if (size && /^\d+$/.test(size) && Number(size) > maximum) {
    await message.body?.cancel();
    return undefined;
  }
  if (!message.body) return new Uint8Array();
  const reader = message.body.getReader();
  const chunks: Uint8Array[] = [];
  let sizeRead = 0;
  const abort = () => {
    void reader.cancel(signal?.reason).catch(() => undefined);
  };
  signal?.addEventListener("abort", abort, { once: true });
  try {
    signal?.throwIfAborted();
    for (;;) {
      const item = await reader.read();
      signal?.throwIfAborted();
      if (item.done) break;
      sizeRead += item.value.byteLength;
      if (sizeRead > maximum) {
        await reader.cancel();
        return undefined;
      }
      chunks.push(item.value);
    }
  } finally {
    signal?.removeEventListener("abort", abort);
    reader.releaseLock();
  }
  const bytes = new Uint8Array(sizeRead);
  let offset = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return bytes;
}

function safeDecode(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

export function filename(url: string): string | undefined {
  const name = safeDecode(new URL(url).pathname.replace(/\/+$/, "").split("/").at(-1) ?? "");
  const canonical = Object.hasOwn(ALIASES, name) ? ALIASES[name] : name;
  return SOURCE_NAMES.has(canonical) ? canonical : undefined;
}

export function isCff(name: string | undefined): boolean {
  const base = name?.split(/[/\\]/).at(-1);
  return base === "CITATION.cff" || base === "citation.cff";
}

// CITATION.cff bytes in one request, summed. A fetched CFF over the cap answers 502, like any other
// fetched record the Worker can't use.
export function capCff(size: number, status = 413) {
  if (size > CFF_LIMIT) {
    throw new Problem(
      status,
      "the CITATION.cff content is larger than 20 kB, the hosted limit: run `citesync lint` on it locally or open it in the Playground at https://simonvanlierde.com/citesync/",
    );
  }
}

function urlText(reason: string): string | undefined {
  if (reason.length > 2048 || /[^\x21-\x7e]/.test(reason)) {
    return "the url must be one URL of at most 2048 characters, without spaces, control characters or non-ASCII characters (percent-encode them in the path)";
  }
  return reason.includes("\\") ? "the url must not contain a backslash" : undefined;
}

function selfPath(path: string): boolean {
  const parts: string[] = [];
  const decoded = path.replace(/%([0-9a-f]{2})/gi, (_, hex) => String.fromCharCode(Number.parseInt(hex, 16)));
  for (const part of decoded.toLowerCase().split("/")) {
    if (part === "..") parts.pop();
    else if (part && part !== ".") parts.push(part);
  }
  return parts[0] === "citesync" && parts[1] === "api";
}

export function checkUrl(raw: string): string | undefined {
  const badText = urlText(raw);
  if (badText) return badText;
  if (!/^https:/i.test(raw)) return "the url must start with https://";
  // Check the authority before URL normalization. fetch uses the same URL parser as new URL.
  const authority = /^https:\/\/([^/?#]*)/i.exec(raw)?.[1];
  if (!authority) return "the url has no host name";
  if (authority.includes("@")) return "the url must not hold a user name or password";
  if (authority.includes("%")) return "the url's host name must not be percent-encoded";
  if (authority.startsWith("[")) return "the url must name a host, not an IP address";
  const [name, port, ...other] = authority.split(":");
  if (other.length || (port && (!/^\d+$/.test(port) || Number(port) > 65535))) return "the url is not a valid URL";
  if (port && Number(port) !== 443) return "the url must use the default HTTPS port";
  const host = name.toLowerCase().replace(/\.$/, "");
  if (!host) return "the url has no host name";
  if (/^(?:0x[\da-f]*|\d+)$/i.test(host.split(".").at(-1) ?? "")) return "the url must name a host, not an IP address";
  if (!host.includes(".") || PRIVATE_SUFFIXES.some((suffix) => host.endsWith(suffix)))
    return "the url must name a public host";
  if (!/^[a-z0-9-]+(?:\.[a-z0-9-]+)+$/.test(host))
    return "the url's host name may hold only ASCII letters, digits, hyphens and dots";
  try {
    const path = new URL(raw).pathname;
    if (
      (host === "simonvanlierde.com" && selfPath(path)) ||
      (host.endsWith(".workers.dev") && host.split(".")[0].endsWith("citesync-api"))
    )
      return "the url points at this API";
  } catch {
    return "the url is not a valid URL";
  }
  return undefined;
}

export function clientKey(ip: string): string {
  if (!ip.includes(":")) return ip;
  try {
    const host = new URL(`https://[${ip}]/`).hostname.slice(1, -1);
    const [left, right] = host.split("::");
    const start = left ? left.split(":") : [];
    const end = right ? right.split(":") : [];
    const groups =
      right === undefined ? start : [...start, ...Array<string>(8 - start.length - end.length).fill("0"), ...end];
    const network = groups.slice(0, 4).join(":");
    return `${new URL(`https://[${network}::]/`).hostname.slice(1, -1)}/64`;
  } catch {
    return ip;
  }
}

export type FetchOne = (url: string, init: RequestInit) => Promise<Response>;

export async function fetchRecord(
  target: string,
  named: boolean,
  signal: AbortSignal,
  upstream: FetchOne,
  userAgent: string,
): Promise<Uint8Array<ArrayBuffer>> {
  let url = target;
  for (let hop = 0; hop <= 3; hop++) {
    try {
      const response = await upstream(url, {
        redirect: "manual",
        signal,
        headers: { "user-agent": userAgent, accept: named ? `${ACCEPT}, */*;q=0.1` : ACCEPT },
      });
      const { status, headers, body } = response;
      if (REDIRECT.has(status)) {
        await body?.cancel();
        const location = headers.get("location");
        if (!location) throw new Problem(502, `the record URL answered HTTP ${status} without a Location`);
        let reason = urlText(location);
        if (!reason) {
          try {
            // Validate an absolute redirect before WHATWG can reinterpret its authority.
            url = /^[a-z][a-z0-9+.-]*:/i.test(location)
              ? location
              : location.startsWith("//")
                ? `https:${location}`
                : new URL(location, url).href;
            reason = checkUrl(url);
          } catch {
            reason = "the url is not a valid URL";
          }
        }
        if (reason) throw new Problem(502, `the record URL redirects to a URL that may not be fetched: ${reason}`);
        continue;
      }
      if (!response.ok) {
        await body?.cancel();
        throw new Problem(502, `the record URL answered HTTP ${status}`);
      }
      const type = media(headers.get("content-type") ?? "");
      if (type === "text/html" || type === "application/xhtml+xml") {
        await body?.cancel();
        throw new Problem(
          502,
          "the record URL returned an HTML page, not a JSON-LD record: use the URL of the record's JSON (on HSSI, the record URL with ?view=jsonld)",
        );
      }
      if (!isDocument(type, named, true)) {
        await body?.cancel();
        throw new Problem(502, `the record URL returned ${type || "no content type"}, not a supported metadata type`);
      }
      const bytes = await boundedBody(response, LIMIT, signal);
      if (!bytes) throw new Problem(502, TOO_BIG);
      return bytes;
    } catch (error) {
      if (error instanceof Problem) throw error;
      if (signal.reason?.name === "TimeoutError" || (error as Error)?.name === "TimeoutError") {
        throw new Problem(504, "the record URL did not answer within 10 seconds");
      }
      throw new Problem(502, "the record URL could not be fetched");
    }
  }
  throw new Problem(502, "the record URL redirects more than 3 times");
}
