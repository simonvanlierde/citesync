"""Fetch citation metadata from known services and replay recorded responses."""

import datetime as dt
import hashlib
import json
import os
import shutil
import stat
import tempfile
from base64 import b64decode, b64encode
from collections.abc import Awaitable, Callable
from dataclasses import asdict, dataclass, field
from http.client import HTTPException
from pathlib import Path
from urllib.error import HTTPError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener

from citesync.errors import CheckError

MAX_RESPONSE_BYTES = 4_000_000
MAX_CITATION_RESPONSES = 10
MAX_CAPTURE_BYTES = 54_000_000  # Ten 4 MB responses in base64, plus the JSON manifest.
type FetchOne = Callable[[str], Awaitable[tuple[int, bytes]]]
_HOSTS = {
    "api.crossref.org": "crossref",
    "api.datacite.org": "datacite",
    "export.arxiv.org": "arxiv",
    "api.github.com": "github",
    "raw.githubusercontent.com": "github",
    "api.openalex.org": "openalex",
}
CITATION_PROVIDERS = tuple(sorted(set(_HOSTS.values())))


class ProviderError(CheckError):
    """The provider lookup could not complete, separate from a bad request or replay."""

    def __init__(self, message: str, *, timeout: bool = False) -> None:
        super().__init__(message)
        self.timeout = timeout


class _NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *_args: object, **_kwargs: object) -> None:
        return None


def fetch(url: str) -> tuple[int, bytes]:
    """Read a bounded response without following redirects or sending credentials."""
    provider = _provider(url)
    request = Request(  # noqa: S310 - _provider checks HTTPS and the full host against the allowlist
        url, headers={"User-Agent": "citesync (https://github.com/simonvanlierde/citesync)"}
    )
    try:
        with build_opener(_NoRedirect()).open(request, timeout=15) as response:
            status = response.status
            data = response.read(MAX_RESPONSE_BYTES + 1)
    except HTTPError as err:
        with err:
            status, data = err.code, b""
    except (HTTPException, OSError) as err:
        timeout = isinstance(getattr(err, "reason", err), TimeoutError)
        msg = f"{provider} timed out" if timeout else f"{provider} unavailable"
        raise ProviderError(msg, timeout=timeout) from err
    return status, _checked_body(provider, status, data)


async def fetch_cli(url: str) -> tuple[int, bytes]:
    """Use blocking I/O in the CLI, which resolves one citation before it exits."""
    return fetch(url)


def _checked_body(provider: str, status: int, data: bytes) -> bytes:
    if status == 404:
        return b""
    if status in {301, 308}:
        msg = f"{provider} reports the resource moved (HTTP {status}); cite its current URL"
        raise ProviderError(msg)
    if status != 200:
        msg = f"{provider} unavailable (HTTP {status})"
        raise ProviderError(msg)
    if len(data) > MAX_RESPONSE_BYTES:
        msg = "citation metadata response exceeds 4 MB"
        raise ProviderError(msg)
    return data


def _provider(url: str) -> str:
    parsed = urlsplit(url)
    provider = _HOSTS.get(parsed.netloc)
    if provider is None or parsed.scheme != "https" or parsed.fragment:
        msg = "unsupported citation metadata endpoint"
        raise CheckError(msg)
    return provider


@dataclass(frozen=True)
class Response:
    """One response and the evidence needed to verify it."""

    provider: str
    url: str
    status: int
    retrieved_at: str
    sha256: str
    file: str


def _read(path: Path, limit: int, too_big: str) -> bytes:
    expected = path.lstat()
    msg = f"{path.name}: expected a regular file in the citation capture"
    if not stat.S_ISREG(expected.st_mode):
        raise CheckError(msg)
    # The directory entry can change between inspection and open.
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0) | getattr(os, "O_BINARY", 0)
    with os.fdopen(os.open(path, flags), "rb") as stream:
        opened = os.fstat(stream.fileno())
        if not stat.S_ISREG(opened.st_mode) or not os.path.samestat(expected, opened):
            raise CheckError(msg)
        if opened.st_size <= limit:
            data = stream.read(limit + 1)
            if len(data) <= limit:
                return data
        msg = f"{path.name}: {too_big}"
        raise CheckError(msg)


@dataclass
class Responses:
    """Live metadata response capture, or a replay that never calls the network."""

    mapping: str
    fetch_one: FetchOne | None = None
    _records: dict[str, tuple[Response, bytes]] = field(default_factory=dict, init=False)

    def load_directory(self, directory: Path) -> None:
        """Read a capture written by the CLI without opening any other files."""

        def read(name: str) -> bytes:
            return _read(directory / name, MAX_RESPONSE_BYTES, "citation response exceeds 4 MB")

        try:
            manifest = json.loads(read("responses.json"))
        except (OSError, ValueError, RecursionError) as err:
            msg = "cannot read citation capture"
            raise CheckError(msg) from err
        self._load(manifest, read)

    def load_file(self, path: Path) -> None:
        """Read a portable capture or the JSON report that contains it."""
        try:
            capture = json.loads(_read(path, MAX_CAPTURE_BYTES, "citation capture exceeds 54 MB"))
        except (OSError, ValueError, RecursionError) as err:
            msg = "cannot read citation capture"
            raise CheckError(msg) from err
        self.load_json(capture)

    def load_json(self, capture: object) -> None:
        """Read a capture or the JSON report that contains it."""
        if isinstance(capture, dict):
            capture = capture.get("capture", capture)
        if not isinstance(capture, dict) or not isinstance(files := capture.get("files"), dict):
            msg = "cannot read citation capture"
            raise CheckError(msg)

        def read(name: str) -> bytes:
            encoded = files[name]
            if not isinstance(encoded, str) or len(encoded) > 4 * ((MAX_RESPONSE_BYTES + 2) // 3):
                msg = f"{name}: expected a base64 citation response up to 4 MB"
                raise CheckError(msg)
            body = b64decode(encoded, validate=True)
            if len(body) > MAX_RESPONSE_BYTES:
                msg = f"{name}: citation response exceeds 4 MB"
                raise CheckError(msg)
            return body

        self._load(capture.get("manifest"), read)

    def _load(self, manifest: object, read: Callable[[str], bytes]) -> None:
        if not isinstance(manifest, dict):
            msg = "cannot read citation capture"
            raise CheckError(msg)
        try:
            if manifest["schema_version"] != 1 or manifest["mapping_sha256"] != self.mapping:
                msg = "citation capture uses a different schema or mapping"
                raise CheckError(msg)
            rows = manifest["responses"]
            if not isinstance(rows, list) or len(rows) > MAX_CITATION_RESPONSES:
                msg = "citation capture has an invalid response list"
                raise CheckError(msg)
            for index, row in enumerate(rows, 1):
                record = Response(**row)
                if not self._valid(record, index):
                    msg = f"citation capture has an invalid response at position {index}"
                    raise CheckError(msg)
                body = read(record.file)
                if hashlib.sha256(body).hexdigest() != record.sha256:
                    msg = f"citation capture checksum differs for {record.file}"
                    raise CheckError(msg)
                self._records[record.url] = record, body
        except (OSError, ValueError, KeyError, TypeError, AttributeError, RecursionError) as err:
            msg = "cannot read citation capture"
            raise CheckError(msg) from err

    def _valid(self, record: Response, index: int) -> bool:
        url = urlsplit(record.url)
        provider = _HOSTS.get(url.netloc)
        timestamp = dt.datetime.fromisoformat(record.retrieved_at)
        return (
            record.file == f"response-{index}.bin"
            and provider is not None
            and provider == record.provider
            and url.scheme == "https"
            and not url.fragment
            and record.url not in self._records
            and type(record.status) is int
            and record.status in {200, 404}
            and timestamp.utcoffset() == dt.timedelta()
        )

    async def get(self, url: str) -> bytes | None:
        """Return response bytes, or None on HTTP 404."""
        provider = _provider(url)
        if url not in self._records:
            if self.fetch_one is None:
                msg = f"citation capture lacks a response for {provider}"
                raise CheckError(msg)
            if len(self._records) >= MAX_CITATION_RESPONSES:
                msg = "citation lookup needs more than 10 responses"
                raise CheckError(msg)
            try:
                status, body = await self.fetch_one(url)
            except TimeoutError as err:
                msg = f"{provider} timed out"
                raise ProviderError(msg, timeout=True) from err
            except OSError as err:
                msg = f"{provider} unavailable"
                raise ProviderError(msg) from err
            body = _checked_body(provider, status, body)
            record = Response(
                provider,
                url,
                status,
                dt.datetime.now(dt.UTC).isoformat(timespec="seconds"),
                hashlib.sha256(body).hexdigest(),
                f"response-{len(self._records) + 1}.bin",
            )
            self._records[url] = record, body
        record, body = self._records[url]
        return body if record.status == 200 else None

    async def required(self, url: str) -> bytes:
        """Return response bytes, raising if the provider has no such resource."""
        body = await self.get(url)
        if body is None:
            msg = f"no record at {_HOSTS[urlsplit(url).netloc]}"
            raise CheckError(msg)
        return body

    def manifest(self) -> dict[str, object]:
        """Report hashes, URLs and timestamps without embedding provider payloads."""
        return {
            "schema_version": 1,
            "mapping_sha256": self.mapping,
            "responses": [asdict(record) for record, _ in self._records.values()],
        }

    def capture(self) -> dict[str, object]:
        """Bundle the manifest and response files so clients can replay without a directory."""
        return {
            "manifest": self.manifest(),
            "files": {record.file: b64encode(body).decode("ascii") for record, body in self._records.values()},
        }

    def save(self, destination: Path) -> None:
        """Save raw responses to a new directory, which appears only once every file is written."""
        staging = None
        try:
            staging = Path(tempfile.mkdtemp(prefix=f".{destination.name}.", dir=destination.parent))
            for record, body in self._records.values():
                (staging / record.file).write_bytes(body)
            (staging / "responses.json").write_text(json.dumps(self.manifest(), indent=2) + "\n", encoding="utf-8")
            mask = os.umask(0)
            os.umask(mask)
            setgid = destination.parent.stat().st_mode & stat.S_ISGID  # mkdir keeps a setgid parent's bit
            staging.chmod(setgid | (0o777 & ~mask))  # mkdtemp makes it owner-only; match a plain mkdir
            staging.rename(destination)
            staging = None
        except OSError as err:
            msg = f"{destination}: can't save responses: {err.strerror}"
            raise CheckError(msg) from err
        finally:
            if staging is not None:
                shutil.rmtree(staging, ignore_errors=True)
