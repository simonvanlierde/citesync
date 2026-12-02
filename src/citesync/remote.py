"""Client for lints that explicitly ask the public API to fetch a URL."""

import json
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode, urlsplit
from urllib.request import HTTPRedirectHandler, build_opener

from citesync.errors import CheckError


def lint_url(url: str, filename: str | None = None) -> dict:
    """Send the public URL (not local files or credentials) to the CiteSync service."""
    msg = "use a public HTTPS URL with no username or password"
    try:
        parts = urlsplit(url)
    except ValueError as err:
        raise CheckError(msg) from err
    if parts.scheme != "https" or not parts.hostname or parts.username is not None or parts.password is not None:
        raise CheckError(msg)
    params = {"url": url}
    if filename is not None:
        params["filename"] = filename
    endpoint = "https://simonvanlierde.com/citesync/api/v1/lint?" + urlencode(params)
    try:
        with build_opener(_NoRedirect()).open(endpoint, timeout=15) as response:
            return json.load(response)
    except HTTPError as err:
        with err:
            try:
                detail = json.load(err)["detail"]
            except (TypeError, KeyError, ValueError):
                detail = f"the API answered HTTP {err.code}"
        raise CheckError(detail) from err
    except (OSError, URLError, ValueError) as err:
        msg = "the CiteSync API did not return a lint report"
        raise CheckError(msg) from err


class _NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *_args: object, **_kwargs: object) -> None:
        return None
