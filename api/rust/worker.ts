import { type CiteEngine, cite } from "./cite";
import openapi from "./openapi-v1.json";
import {
  BASE,
  boundedBody,
  checkUrl,
  clientKey,
  decode,
  digest,
  type FetchOne,
  fetchRecord,
  filename,
  isDocument,
  LIMIT,
  media,
  Problem,
  TIMEOUT_MS,
  TOO_BIG,
  utf8,
} from "./transport";

type Limiter = { limit(options: { key: string }): Promise<{ success: boolean }> };
// GITHUB_TOKEN is an optional secret that lifts the GitHub API rate limit for hosted cite.
export type Env = { LINT_LIMITER: Limiter; GITHUB_TOKEN?: string };
export type Engine = {
  lint(
    files: [label: string, filename: string | undefined, bytes: Uint8Array][],
    format: string,
    version: string,
  ): string;
  rules(version: string): string;
} & CiteEngine;

const CORS = {
  "access-control-allow-origin": "*",
  "access-control-expose-headers": "etag, retry-after",
  "x-content-type-options": "nosniff",
};

const METHODS: Record<string, string> = {
  "": "GET, HEAD, OPTIONS",
  "/openapi.json": "GET, HEAD, OPTIONS",
  "/rules": "GET, HEAD, OPTIONS",
  "/lint": "GET, HEAD, POST, OPTIONS",
  "/source": "GET, HEAD, OPTIONS",
  "/cite": "POST, OPTIONS",
  "/validate": "POST, OPTIONS",
};

const TITLES: Record<number, string> = {
  400: "Bad Request",
  404: "Not Found",
  405: "Method Not Allowed",
  413: "Request Entity Too Large",
  415: "Unsupported Media Type",
  429: "Too Many Requests",
  500: "Internal Server Error",
  502: "Bad Gateway",
  504: "Gateway Timeout",
};

const JSON_TYPE = "application/json";
const NO_STORE = "no-store";
const STATIC = "public, max-age=3600";
const LINT_NAMES = new Set(openapi.components.schemas.LintFilename.enum);
// Linting a larger CITATION.cff can pass the 10 ms CPU limit of Workers Free. The CLI and Playground have no cap.
const CFF_LIMIT = 20_000;

// A fetched CFF over the cap answers 502, like any other fetched record the Worker can't use.
function capCff(name: string | undefined, bytes: Uint8Array, status = 413) {
  const base = name?.split(/[/\\]/).at(-1);
  if ((base === "CITATION.cff" || base === "citation.cff") && bytes.length > CFF_LIMIT) {
    throw new Problem(
      status,
      "the CITATION.cff is larger than 20 kB, the hosted limit: run `citesync lint` on it locally or open it in the Playground at https://simonvanlierde.com/citesync/",
    );
  }
}

function reply(body: string | null, status: number, headers: HeadersInit = {}): Response {
  const values = new Headers(headers);
  for (const [key, value] of Object.entries(CORS)) values.set(key, value);
  return new Response(body, { status, headers: values });
}

async function jsonReply(body: string, cache: string, tag?: string | null): Promise<Response> {
  const etag = `"${(await digest(new TextEncoder().encode(body))).slice(0, 32)}"`;
  const tags = tag?.split(",").map((value) => value.trim().replace(/^W\//, "")) ?? [];
  if (tags.includes("*") || tags.includes(etag)) return reply(null, 304, { etag, "cache-control": NO_STORE });
  return reply(body, 200, { "content-type": JSON_TYPE, "cache-control": cache, etag });
}

async function bodyJson(request: Request, limit: number): Promise<Record<string, unknown>> {
  const type = request.headers.get("content-type") ?? "";
  if (media(type) !== JSON_TYPE || !utf8(type)) throw new Problem(415, "send a UTF-8 application/json body");
  const bytes = await boundedBody(request, limit, request.signal);
  if (!bytes) throw new Problem(413, `the request is larger than ${limit.toLocaleString("en-US")} bytes`);
  try {
    const value: unknown = JSON.parse(decode(bytes));
    if (typeof value !== "object" || value === null || Array.isArray(value)) throw new Error();
    return value as Record<string, unknown>;
  } catch {
    throw new Problem(400, "send a JSON object");
  }
}

function batch(payload: Record<string, unknown>, engine: Engine, version: string): string {
  const files = payload.files;
  if (typeof files !== "object" || !files || Array.isArray(files)) {
    throw new Problem(400, "give files as an object of filenames and UTF-8 text");
  }
  const entries = Object.entries(files);
  if (
    !entries.length ||
    entries.some(
      ([name, text]) =>
        !name || name.includes("\0") || !name.isWellFormed() || typeof text !== "string" || !text.isWellFormed(),
    )
  ) {
    throw new Problem(400, "give files as an object of filenames and UTF-8 text");
  }
  if (entries.length > 64) throw new Problem(400, "give at most 64 files");
  const format = Object.hasOwn(payload, "format") ? payload.format : "json";
  if (format !== "json" && format !== "jsonl" && format !== "sarif")
    throw new Problem(400, "format must be json, jsonl or sarif");
  const encoder = new TextEncoder();
  return engine.lint(
    entries.map(([name, text]) => {
      const bytes = encoder.encode(text as string);
      capCff(name, bytes);
      return [name, name, bytes];
    }),
    format,
    version,
  );
}

type Options = {
  version: string;
  mapping: { tag: string; commit: string; sha256: string };
  upstream?: FetchOne;
  timeoutMs?: number;
};

export function createWorker(engine: Engine, { version, mapping, upstream = fetch, timeoutMs = TIMEOUT_MS }: Options) {
  const userAgent = `citesync-api/${version} (+https://github.com/simonvanlierde/citesync)`;
  const spec = JSON.stringify({ ...openapi, info: { ...openapi.info, version } }, null, 2);

  async function route(request: Request, env: Env, path: string, query: URLSearchParams): Promise<Response> {
    const method = request.method;
    const allowed = Object.hasOwn(METHODS, path) && METHODS[path];
    if (!allowed) throw new Problem(404, `no such endpoint; see ${BASE}/openapi.json`);
    if (method === "OPTIONS") {
      return reply(null, 204, {
        "access-control-allow-methods": "GET, POST, OPTIONS",
        "access-control-allow-headers": "content-type, if-none-match",
        "access-control-max-age": "86400",
      });
    }
    if (!allowed.split(", ").includes(method)) {
      const detail =
        path === "/lint"
          ? "use GET with ?url= or POST the record"
          : `use ${allowed.split(",")[0]} for ${path === "/source" ? path : BASE + path}`;
      throw new Problem(405, detail, { allow: allowed });
    }
    const tag = request.headers.get("if-none-match");
    if (path === "/rules") return jsonReply(engine.rules(version), STATIC, tag);
    if (path === "" || path === "/openapi.json") return jsonReply(spec, STATIC, tag);

    const { success } = await env.LINT_LIMITER.limit({
      key: clientKey(request.headers.get("cf-connecting-ip") ?? "unknown"),
    });
    if (!success)
      throw new Problem(
        429,
        path === "/lint" || path === "/source"
          ? "too many lint requests; try again in a minute"
          : "too many requests; try again in a minute",
        { "retry-after": "60" },
      );

    if (path === "/validate") {
      return jsonReply(batch(await bodyJson(request, LIMIT), engine, version), NO_STORE);
    }
    if (path === "/cite") {
      const payload = await bodyJson(request, 6_000_000);
      const signal = AbortSignal.any([request.signal, AbortSignal.timeout(timeoutMs)]);
      return jsonReply(
        JSON.stringify(await cite(payload, signal, upstream, userAgent, engine, version, mapping, env.GITHUB_TOKEN)),
        NO_STORE,
      );
    }

    const names = query.getAll("filename");
    if (path === "/source" && [...query.keys()].some((key) => key !== "url")) {
      throw new Problem(400, "give only ?url= and URL-encode the record URL");
    }
    if (names.length > 1 || (names.length === 1 && !LINT_NAMES.has(names[0]))) {
      throw new Problem(400, "give at most one supported metadata filename as ?filename=");
    }
    const explicit = names[0];
    if (method === "POST") {
      if ([...query.keys()].some((key) => key !== "filename")) {
        throw new Problem(400, "POST /lint accepts only an optional ?filename=<supported-file>");
      }
      const type = request.headers.get("content-type") ?? "";
      if (!isDocument(media(type), explicit !== undefined)) {
        throw new Problem(415, "send the file as JSON, JSON-LD, YAML, TOML, XML or plain text");
      }
      if (!utf8(type)) throw new Problem(415, "send the record as UTF-8, with charset=utf-8 or no charset");
      const bytes = await boundedBody(request, LIMIT, request.signal);
      if (!bytes) throw new Problem(413, TOO_BIG);
      capCff(explicit, bytes);
      return jsonReply(engine.lint([[explicit ?? "codemeta.json", explicit, bytes]], "json", version), NO_STORE);
    }

    if ([...query.keys()].some((key) => key !== "url" && key !== "filename")) {
      throw new Problem(
        400,
        "give only ?url= and optional filename, and URL-encode the record URL so its own & and = stay in it",
      );
    }
    const urls = query.getAll("url");
    if (urls.length !== 1) throw new Problem(400, "give one record URL as ?url=https://...");
    const target = urls[0];
    const reason = checkUrl(target);
    if (reason) throw new Problem(400, reason);
    const inferred = explicit === undefined ? filename(target) : undefined;
    if (path === "/lint" && inferred !== undefined && !LINT_NAMES.has(inferred)) {
      throw new Problem(400, `${inferred}: unsupported metadata format`);
    }
    const signal = AbortSignal.any([request.signal, AbortSignal.timeout(timeoutMs)]);
    const bytes = await fetchRecord(target, Boolean(explicit ?? inferred), signal, upstream, userAgent);
    if (path === "/source") {
      let text: string;
      try {
        text = decode(bytes);
      } catch {
        throw new Problem(502, "the fetched record is not UTF-8");
      }
      return reply(JSON.stringify({ text, filename: inferred ?? null }), 200, {
        "content-type": JSON_TYPE,
        "cache-control": NO_STORE,
      });
    }
    const hint = explicit ?? (inferred === "codemeta.json" ? undefined : inferred);
    capCff(hint, bytes, 502);
    return jsonReply(engine.lint([[target, hint, bytes]], "json", version), NO_STORE, tag);
  }

  return {
    async fetch(request: Request, env: Env): Promise<Response> {
      const url = new URL(request.url);
      const full = url.pathname.replace(/\/$/, "");
      const path = full === BASE || full.startsWith(`${BASE}/`) ? full.slice(BASE.length) : "?";
      let response: Response;
      try {
        response = await route(request, env, path, url.searchParams);
      } catch (error) {
        const problem =
          error instanceof Problem
            ? error
            : new Problem(500, path === "/lint" ? "the lint failed" : "the operation failed");
        response = reply(
          JSON.stringify({
            type: "about:blank",
            title: TITLES[problem.status],
            status: problem.status,
            detail: problem.message,
          }),
          problem.status,
          { "content-type": "application/problem+json", "cache-control": NO_STORE, ...problem.headers },
        );
      }
      if (request.method === "HEAD") {
        await response.body?.cancel();
        return reply(null, response.status, response.headers);
      }
      return response;
    },
  };
}
