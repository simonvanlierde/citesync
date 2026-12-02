"""The Workers entry point: the runtime's request, fetch, body stream and rate limiter, around ``lint_api``.

Everything imported and run at module level lands in the deploy-time memory snapshot, so a request
pays only for its own lint. Nothing here logs: URLs and records stay out of the Worker's logs.
"""

import lint_api
from js import AbortSignal, Object, fetch  # ty: ignore[import-not-found]
from lint_api import ACCEPT, MAX_BYTES, TIMEOUT_SECONDS, USER_AGENT, Upstream, UpstreamError, rate_key, wants_body
from pyodide.ffi import JsException, to_js  # ty: ignore[import-not-found]
from workers import Response, WorkerEntrypoint  # ty: ignore[import-not-found]

# Run one lint now, so the vocabulary and mapping citesync reads on first use are in the snapshot.
lint_api.lint_reply(b'{"@context": "https://w3id.org/codemeta/3.0", "name": "x"}', "warm.json", cacheable=False)


def _js(value: dict) -> object:
    return to_js(value, dict_converter=Object.fromEntries)


async def _read(stream: object) -> bytes | None:
    """The bytes of ``stream``, or None once they pass MAX_BYTES (the rest is not read)."""
    if stream is None:
        return b""
    reader = stream.getReader()  # ty: ignore[missing-attribute]
    data = bytearray()
    while True:
        chunk = await reader.read()
        if chunk.done:
            return bytes(data)
        data += chunk.value.to_bytes()
        if len(data) > MAX_BYTES:
            await reader.cancel()
            return None


def _fetcher(signal: object) -> lint_api.FetchOne:
    """One upstream hop under ``signal``, the request's single deadline across redirects and body."""

    async def fetch_one(url: str) -> Upstream:
        try:
            got = await fetch(
                url,
                _js(
                    {
                        "redirect": "manual",
                        "signal": signal,
                        "headers": {"user-agent": USER_AGENT, "accept": ACCEPT},
                    }
                ),
            )
            content_type = got.headers.get("content-type") or ""
            length = got.headers.get("content-length") or ""
            too_big = length.isdigit() and int(length) > MAX_BYTES
            # A redirect, an error page or HTML is refused on its status and type alone.
            if too_big or not wants_body(got.status, content_type):
                if got.body:
                    await got.body.cancel()
                body = None if too_big else b""
            else:
                body = await _read(got.body)
            return Upstream(got.status, got.headers.get("location"), content_type, body)
        except JsException as err:
            raise UpstreamError(timeout=err.name == "TimeoutError") from None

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

        reply = await lint_api.handle(
            js_request.method,
            js_request.url,
            headers,
            read_body=lambda: _read(js_request.body),
            fetch_one=_fetcher(AbortSignal.timeout(TIMEOUT_SECONDS * 1000)),
            allow=allow,
        )
        return Response(reply.body or None, status=reply.status, headers=reply.headers)
