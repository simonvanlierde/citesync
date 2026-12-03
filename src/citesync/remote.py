"""Client for lints that explicitly ask the public API to fetch a URL."""

import json
from collections.abc import Callable
from http.client import HTTPException
from typing import Any
from urllib.error import HTTPError
from urllib.parse import urlencode
from urllib.request import HTTPRedirectHandler, Request, build_opener

from citesync.cli import _version
from citesync.errors import CheckError
from citesync.remote_url import SITE, check_url

_MAX_REPORT_BYTES = 4_000_000


def _read_json(read: Callable[[int], bytes]) -> Any:  # noqa: ANN401 - JSON has no fixed shape
    body = read(_MAX_REPORT_BYTES + 1)
    if len(body) > _MAX_REPORT_BYTES:
        msg = "the lint report exceeds 4 MB"
        raise ValueError(msg)
    return json.loads(body)


def lint_url(url: str, filename: str | None = None) -> dict:
    """Send a public URL to the CiteSync service and validate the returned report."""
    if reason := check_url(url):
        raise CheckError(reason)
    params = {"url": url}
    if filename is not None:
        params["filename"] = filename
    endpoint = f"https://{SITE}/citesync/api/v1/lint?" + urlencode(params)
    request = Request(endpoint, headers={"User-Agent": f"citesync/{_version()}"})
    try:
        with build_opener(_NoRedirect()).open(request, timeout=15) as response:
            report = _read_json(response.read)
    except HTTPError as err:
        with err:
            detail = _problem_detail(err)
        raise CheckError(detail) from err
    except (HTTPException, OSError, ValueError, RecursionError) as err:
        msg = "the CiteSync API did not return a lint report"
        raise CheckError(msg) from err
    summary = report.get("summary") if isinstance(report, dict) else None
    if (
        not isinstance(summary, dict)
        or type(summary.get("errors")) is not int
        or summary["errors"] < 0
        or not isinstance(report.get("findings"), list)
    ):
        msg = "the CiteSync API did not return a lint report"
        raise CheckError(msg)
    return report


def _problem_detail(error: HTTPError) -> str:
    try:
        document = _read_json(error.read)
    except (HTTPException, OSError, ValueError, RecursionError):
        document = None
    if isinstance(document, dict) and isinstance(detail := document.get("detail"), str) and detail:
        return detail
    return f"the API answered HTTP {error.code}"


class _NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *_args: object, **_kwargs: object) -> None:
        return None
