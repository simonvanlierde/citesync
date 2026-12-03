"""The Workers entry point: the runtime's request, fetch, body stream and rate limiter, around ``lint_api``.

Everything imported and run at module level lands in the deploy-time memory snapshot, so a request
pays only for its own lint. Nothing here logs: URLs and records stay out of the Worker's logs.
"""

import json
from urllib.parse import parse_qsl, urlsplit

import lint_api
from js import AbortSignal, Object, fetch  # ty: ignore[import-not-found]
from lint_api import (
    ACCEPT,
    MAX_BYTES,
    TIMEOUT_SECONDS,
    USER_AGENT,
    Upstream,
    UpstreamError,
    rate_key,
    remote_filename,
    request_bytes,
    wants_body,
)
from pyodide.ffi import JsException, to_js  # ty: ignore[import-not-found]
from wasm_compute import RESPONSE_LIMIT, WasmCompute
from workers import Response, WorkerEntrypoint  # ty: ignore[import-not-found]

from citesync.cite_http import MAX_RESPONSE_BYTES, FetchOne, ProviderError

lint_api.warm()


def _js(value: dict) -> object:
    return to_js(value, dict_converter=Object.fromEntries)


async def _read(stream: object, limit: int = MAX_BYTES) -> bytes | None:
    """The bytes of ``stream``, or None once they pass ``limit`` (the rest is not read)."""
    if stream is None:
        return b""
    reader = stream.getReader()  # ty: ignore[missing-attribute]
    data = bytearray()
    while True:
        chunk = await reader.read()
        if chunk.done:
            return bytes(data)
        data += chunk.value.to_bytes()
        if len(data) > limit:
            await reader.cancel()
            return None


def _compute(binding: object) -> WasmCompute:
    async def request(payload: dict) -> tuple[int, bytes | None]:
        try:
            response = await binding.fetch(  # ty: ignore[missing-attribute]
                "https://citesync-compute.invalid/compute",
                method="POST",
                headers={"content-type": "application/json"},
                body=json.dumps(payload),
                signal=AbortSignal.timeout(TIMEOUT_SECONDS * 1000),
            )
            if response.status not in {200, 204}:
                if response.body:
                    await response.body.cancel()
                return response.status, None
            return response.status, await _read(response.body, RESPONSE_LIMIT)
        except JsException:
            return 0, None

    return WasmCompute(request)


def _fetcher(signal: object, *, named: bool) -> lint_api.FetchOne:
    """One upstream hop under ``signal``, the request's single deadline across redirects and body."""

    async def fetch_one(url: str) -> Upstream:
        try:
            got = await fetch(
                url,
                _js(
                    {
                        "redirect": "manual",
                        "signal": signal,
                        "headers": {"user-agent": USER_AGENT, "accept": f"{ACCEPT}, */*;q=0.1" if named else ACCEPT},
                    }
                ),
            )
            content_type = got.headers.get("content-type") or ""
            length = got.headers.get("content-length") or ""
            too_big = length.isdigit() and int(length) > MAX_BYTES
            # A redirect, an error page or HTML is refused on its status and type alone.
            if too_big or not wants_body(got.status, content_type, named=named):
                if got.body:
                    await got.body.cancel()
                body = None if too_big else b""
            else:
                body = await _read(got.body)
            return Upstream(got.status, got.headers.get("location"), content_type, body)
        except JsException as err:
            raise UpstreamError(timeout=err.name == "TimeoutError") from None

    return fetch_one


def _cite_fetcher(signal: object) -> FetchOne:
    remaining = MAX_RESPONSE_BYTES

    async def fetch_one(url: str) -> tuple[int, bytes]:
        nonlocal remaining
        try:
            got = await fetch(url, _js({"redirect": "manual", "signal": signal, "headers": {"user-agent": USER_AGENT}}))
            if got.status != 200:
                if got.body:
                    await got.body.cancel()
                return got.status, b""
            body = await _read(got.body, remaining)
        except JsException as err:
            timeout = err.name in {"AbortError", "TimeoutError"}
            msg = "the citation provider timed out" if timeout else "the citation provider could not be reached"
            raise ProviderError(msg, timeout=timeout) from err
        if body is None:
            msg = "citation provider responses exceed 4 MB in total"
            raise ProviderError(msg)
        remaining -= len(body)
        return got.status, body

    return fetch_one


class Default(WorkerEntrypoint):
    """The ``fetch`` handler for every route under /citesync/api/."""

    async def fetch(self, request: object) -> object:
        """Answer one request."""
        js_request = request.js_object  # ty: ignore[missing-attribute]
        headers = {k.lower(): v for k, v in request.headers.items()}  # ty: ignore[missing-attribute]

        async def allow() -> bool:
            key = rate_key(headers.get("cf-connecting-ip", "unknown"))
            outcome = await self.env.LINT_LIMITER.limit(_js({"key": key}))
            return bool(outcome.success)

        signal = AbortSignal.timeout(TIMEOUT_SECONDS * 1000)
        query = parse_qsl(urlsplit(js_request.url).query)
        named = any(key == "filename" or (key == "url" and remote_filename(value)) for key, value in query)
        binding = getattr(self.env, "CITESYNC_COMPUTE", None)
        reply = await lint_api.handle(
            js_request.method,
            js_request.url,
            headers,
            read_body=lambda: _read(js_request.body, request_bytes(js_request.url)),
            fetch_one=_fetcher(signal, named=named),
            cite_fetch=_cite_fetcher(signal),
            allow=allow,
            compute=_compute(binding) if binding is not None else None,
        )
        return Response(reply.body or None, status=reply.status, headers=reply.headers)
