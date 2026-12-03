"""Validate public URLs before the CLI sends them or the Worker fetches them."""

import ipaddress
import posixpath
import re
from urllib.parse import unquote, urlsplit

SITE = "simonvanlierde.com"  # the zone the Worker's route is on
WORKER = "citesync-api"  # the Worker's name in wrangler.jsonc, the first label of its workers.dev host
# WHATWG URL parsing, which fetch() uses, reads a host whose last label is a number as IPv4: 2130706433, 0x7f.1.
_NUMERIC_LABEL = re.compile(r"(0x[0-9a-f]*|[0-9]+)", re.IGNORECASE)
_LOCAL_SUFFIXES = (".localhost", ".local", ".internal", ".home.arpa")
# Only hosts that urlsplit and WHATWG parsing read the same: plain ASCII DNS names.
_DNS_NAME = re.compile(r"[a-z0-9-]+(\.[a-z0-9-]+)+")


def check_url(url: str) -> str | None:  # noqa: C901, PLR0911 - one return per refusal
    """Why ``url`` may not be fetched, or None when it may.

    urlsplit checks the URL, but fetch() parses it the WHATWG way, which reads backslashes as
    slashes and decodes percent-escapes and full-width digits in the host. So the URL must be
    ASCII and the host a plain DNS name, which both parsers read the same.
    """
    if len(url) > 2048 or not url.isascii() or any(c.isspace() or ord(c) < 0x20 or c == "\x7f" for c in url):
        return (
            "the url must be one URL of at most 2048 characters, without spaces, control characters"
            " or non-ASCII characters (percent-encode them in the path)"
        )
    if "\\" in url:
        return "the url must not contain a backslash"
    try:
        parts = urlsplit(url)
        port = parts.port
    except ValueError:
        return "the url is not a valid URL"
    if parts.scheme != "https":
        return "the url must start with https://"
    if "@" in parts.netloc:
        return "the url must not hold a user name or password"
    if "%" in parts.netloc:
        return "the url's host name must not be percent-encoded"
    if port not in {None, 443}:
        return "the url must use the default HTTPS port"
    host = (parts.hostname or "").removesuffix(".")
    if not host:
        return "the url has no host name"
    if _is_ip(host) or _NUMERIC_LABEL.fullmatch(host.rsplit(".", 1)[-1]):
        return "the url must name a host, not an IP address"
    if "." not in host or host == "localhost" or host.endswith(_LOCAL_SUFFIXES):
        return "the url must name a public host"
    if not _DNS_NAME.fullmatch(host):
        return "the url's host name may hold only ASCII letters, digits, hyphens and dots"
    if _is_self(host, parts.path):
        return "the url points at this API"
    return None


def _is_self(host: str, path: str) -> bool:
    """Whether the URL reaches this Worker: its route on :data:`SITE` or its workers.dev host."""
    if host.endswith(".workers.dev") and host.split(".", 1)[0].endswith(WORKER):  # preview hosts too
        return True
    # fetch() resolves dot segments and %2e; the route may match on a decoded path.
    path = posixpath.normpath("/" + unquote(path).lstrip("/")).lower()
    return host == SITE and (path + "/").startswith("/citesync/api/")


def _is_ip(host: str) -> bool:
    try:
        ipaddress.ip_address(host)
    except ValueError:
        return False
    return True
