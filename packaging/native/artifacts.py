# /// script
# requires-python = ">=3.11"
# ///
"""Pack or smoke-test the wheel and archive for one Rust target."""

# ruff: noqa: T201

import argparse
import gzip
import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile
from email.parser import BytesParser
from email.policy import default
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PLATFORMS = {
    "x86_64-unknown-linux-gnu": "manylinux_2_28_x86_64",
    "aarch64-unknown-linux-gnu": "manylinux_2_28_aarch64",
    "x86_64-apple-darwin": "macosx_11_0_x86_64",
    "aarch64-apple-darwin": "macosx_11_0_arm64",
    "x86_64-pc-windows-msvc": "win_amd64",
    "aarch64-pc-windows-msvc": "win_arm64",
}
LICENSE_FILES = ("LICENSE", "NOTICE")
WINDOWS = os.name == "nt"
FIXTURES = ROOT / "crates/core/tests/fixtures"


def need(condition: bool, message: str) -> None:  # noqa: FBT001
    """Stop the package check if an invariant does not hold."""
    if not condition:
        raise ValueError(message)


def sha(data: bytes) -> str:
    """Return a SHA-256 digest in the format used by sha256sum."""
    return hashlib.sha256(data).hexdigest()


def release_version() -> tuple[str, str]:
    """Get the CLI version and its equivalent Python package version."""
    with (ROOT / "crates/cli/Cargo.toml").open("rb") as stream:
        version = str(tomllib.load(stream)["package"]["version"])
    match = re.fullmatch(r"(\d+\.\d+\.\d+)(?:-(alpha|beta|rc)\.(\d+))?", version)
    if not match:
        msg = f"Cargo version {version!r} has no supported wheel equivalent"
        raise ValueError(msg)
    release, stage, number = match.groups()
    if stage:
        release += {"alpha": "a", "beta": "b", "rc": "rc"}[stage] + number
    return version, release


def executable_name(target: str) -> str:
    """Return the one script name installed from the wheel."""
    return "citesync.exe" if target.endswith("-windows-msvc") else "citesync"


def read_wheel(directory: Path, target: str, *, local_linux: bool) -> tuple[Path, bytes, bytes]:
    """Read the binary and dependency inventory from the expected wheel."""
    cargo_version, version = release_version()
    ref = os.environ.get("GITHUB_REF", "")
    if ref.startswith("refs/tags/"):
        need(ref == f"refs/tags/v{cargo_version}", "release tag does not match the Cargo CLI version")
    platform = PLATFORMS[target]
    if local_linux:
        need(target.endswith("-linux-gnu"), "--local-linux requires a Linux GNU target")
        platform = f"linux_{target.split('-', 1)[0]}"
    wheel = directory / f"citesync-{version}-py3-none-{platform}.whl"
    need(set(directory.glob("*.whl")) == {wheel}, f"expected exactly {wheel.name}")
    distribution = f"citesync-{version}"
    script = f"{distribution}.data/scripts/{executable_name(target)}"
    metadata_dir = f"{distribution}.dist-info/"
    with zipfile.ZipFile(wheel) as bundle:
        names = bundle.namelist()
        need(len(set(names)) == len(names), "wheel has duplicate paths")
        need(all(name == script or name.startswith(metadata_dir) for name in names), "wheel contains extra code")
        metadata = BytesParser(policy=default).parsebytes(bundle.read(metadata_dir + "METADATA"))
        need(metadata["Name"] == "citesync" and metadata["Version"] == version, "wheel metadata version mismatch")
        need(not metadata.get_all("Requires-Dist"), "wheel declares runtime dependencies")
        for file in LICENSE_FILES:
            need(
                bundle.read(f"{metadata_dir}licenses/{file}") == (ROOT / file).read_bytes(),
                f"wheel has a different {file}",
            )
        inventory = bundle.read(f"{metadata_dir}sboms/citesync.cyclonedx.json")
        sbom = json.loads(inventory)
        need(
            isinstance(sbom, dict) and sbom.get("bomFormat") == "CycloneDX" and bool(sbom.get("components")),
            "wheel has no CycloneDX component inventory",
        )
        return wheel, bundle.read(script), inventory


def archive_path(directory: Path, target: str) -> Path:
    """Name an archive by version and Rust target."""
    version, _ = release_version()
    suffix = "zip" if target.endswith("-windows-msvc") else "tar.gz"
    return directory / f"citesync-{version}-{target}.{suffix}"


def pack_archive(output: Path, files: dict[str, bytes], exe: str) -> None:
    """Copy the exact wheel executable into a native archive with no runtime."""
    if output.suffix == ".zip":
        with zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED) as archive:
            for name, data in files.items():
                entry = zipfile.ZipInfo(name)
                entry.compress_type = zipfile.ZIP_DEFLATED
                archive.writestr(entry, data)
        return
    with (
        output.open("wb") as stream,
        gzip.GzipFile(filename="", fileobj=stream, mode="wb", mtime=0) as zipped,
        tarfile.open(fileobj=zipped, mode="w") as archive,
    ):
        for name, data in files.items():
            entry = tarfile.TarInfo(name)
            entry.mode = 0o755 if name == exe else 0o644
            entry.size = len(data)
            archive.addfile(entry, io.BytesIO(data))


def unpack_archive(archive: Path, exe: str, directory: Path) -> Path:
    """Extract only the known regular files and verify their modes and text."""
    names = {exe, *LICENSE_FILES}
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as bundle:
            need(sorted(bundle.namelist()) == sorted(names), "unexpected files in ZIP")
            files = {name: bundle.read(name) for name in names}
    else:
        with tarfile.open(archive, "r:gz") as bundle:
            members = bundle.getmembers()
            need(sorted(m.name for m in members) == sorted(names), "unexpected files in tar archive")
            files = {}
            for member in members:
                need(member.isfile(), "expected a regular file in tar archive")
                if member.name == exe:
                    need(member.mode == 0o755, "native archive executable has the wrong mode")
                stream = bundle.extractfile(member)
                if stream is None:
                    msg = f"cannot read {member.name} from archive"
                    raise ValueError(msg)
                with stream:
                    files[member.name] = stream.read()
    for name in LICENSE_FILES:
        need(files[name] == (ROOT / name).read_bytes(), f"native archive has a different {name}")
        (directory / name).write_bytes(files[name])
    binary = directory / exe
    binary.write_bytes(files[exe])
    binary.chmod(0o755)
    return binary


def sums(directory: Path, target: str, paths: tuple[Path, ...]) -> tuple[Path, str]:
    """Calculate hashes for the artifact set, not just its executable."""
    return directory / f"SHA256SUMS-{target}", "".join(f"{sha(p.read_bytes())}  {p.name}\n" for p in paths)


def pack(directory: Path, target: str, *, local_linux: bool) -> None:
    """Create the verified asset set from the built wheel."""
    wheel, binary, inventory = read_wheel(directory, target, local_linux=local_linux)
    archive = archive_path(directory, target)
    exe = executable_name(target)
    pack_archive(archive, {exe: binary, **{file: (ROOT / file).read_bytes() for file in LICENSE_FILES}}, exe)
    sbom = directory / f"{archive.name}.cdx.json"
    sbom.write_bytes(inventory)
    checksums, content = sums(directory, target, (wheel, archive, sbom))
    checksums.write_bytes(content.encode("ascii"))
    print(f"{target}: {exe} SHA-256 {sha(binary)}")


def call(
    argv: list[Path | str],
    *,
    cwd: Path,
    env: dict[str, str],
    code: int = 0,
) -> str:
    """Check the subprocess status and keep stdout for assertions."""
    proc = subprocess.run(argv, cwd=cwd, env=env, capture_output=True, text=True, encoding="utf-8", check=False)  # noqa: S603
    need(
        proc.returncode == code,
        f"{Path(argv[0]).name} exited {proc.returncode}, expected {code}\n{proc.stdout}{proc.stderr}",
    )
    return proc.stdout


def tool(command: str) -> Path:
    """Use an absolute tool path so it works on a restricted PATH."""
    path = shutil.which(command)
    if not path:
        msg = f"{command} is required for the packaging smoke test"
        raise ValueError(msg)
    return Path(path).absolute()


def clean_environment(path: list[Path]) -> dict[str, str]:
    """Pass only operating-system variables needed by the test programs."""
    allowed = {
        "SYSTEMROOT",
        "WINDIR",
        "COMSPEC",
        "PATHEXT",
        "SYSTEMDRIVE",
        "USERPROFILE",
        "TMP",
        "TEMP",
        "TMPDIR",
        "LANG",
        "LC_ALL",
    }
    return {key: value for key, value in os.environ.items() if key.upper() in allowed} | {
        "PATH": os.pathsep.join(map(str, path)),
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_CONFIG_GLOBAL": os.devnull,
    }


def setup_consumer(base: Path, git: Path, env: dict[str, str]) -> Path:
    """Create two test repositories without network traffic or global Git settings."""
    hooks, consumer = base / "hooks", base / "consumer"
    for repo in [hooks, consumer]:
        repo.mkdir()
        call([git, "init", "--quiet"], cwd=repo, env=env)
    # The hook package reads the wheel version from the CLI crate.
    manifests = [".pre-commit-hooks.yaml", "setup.py", "crates/cli/Cargo.toml"]
    for name in manifests:
        (hooks / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / name, hooks / name)
    call([git, "add", *manifests], cwd=hooks, env=env)
    flags = ["-c", "user.name=Release smoke test", "-c", "user.email=release@example.org", "-c", "commit.gpgsign=false"]
    call([git, *flags, "commit", "--quiet", "-m", "test hook manifest"], cwd=hooks, env=env)
    revision = call([git, "rev-parse", "HEAD"], cwd=hooks, env=env).strip()
    config = (
        f"repos:\n  - repo: {hooks.as_uri()}\n    rev: {revision}\n"
        "    hooks:\n      - id: citesync\n      - id: citesync-write\n"
    )
    (consumer / ".pre-commit-config.yaml").write_text(config, encoding="utf-8")
    for name in ("CITATION.cff", "citesync.toml", "codemeta.json"):
        shutil.copyfile(FIXTURES / name, consumer / name)
    call(
        [git, "add", ".pre-commit-config.yaml", "CITATION.cff", "citesync.toml", "codemeta.json"], cwd=consumer, env=env
    )
    call([git, *flags, "commit", "--quiet", "-m", "test consumer"], cwd=consumer, env=env)
    return consumer


def smoke_hooks(binary: Path, sandbox: Path, env: dict[str, str]) -> None:
    """The hooks install the wheel themselves; the check cannot write, and the writer runs only at the manual stage."""
    git, prek, uv = tool("git"), tool("prek"), tool("uv")
    hook_bin = sandbox / "hook-bin"
    hook_bin.mkdir()
    if not WINDOWS:
        for command in (git, uv):
            (hook_bin / command.name).symlink_to(command)
    # citesync stays off PATH. prek builds the hook package with setuptools from PyPI and
    # takes citesync only from the file index, which uv searches first.
    python = Path(sys.executable).parent
    env = env | {
        "PATH": os.pathsep.join(map(str, [hook_bin, python, *([git.parent, uv.parent] if WINDOWS else [])])),
        "PREK_HOME": str(sandbox / "prek"),
        "UV_CACHE_DIR": str(sandbox / "uv-cache"),
        "UV_INDEX": (sandbox / "simple").as_uri(),
        "UV_NO_BUILD_PACKAGE": "citesync",
        "UV_PYTHON_DOWNLOADS": "never",
    }
    need(shutil.which(binary.name, path=env["PATH"]) is None, "citesync is visible to the hooks")
    consumer = setup_consumer(sandbox, git, env)
    output = consumer / "codemeta.json"
    authority = consumer / "CITATION.cff"
    original_output, original_authority = output.read_bytes(), authority.read_bytes()
    check = call([prek, "run", "--all-files", "--color", "never"], cwd=consumer, env=env, code=1)
    need("managed-drift" in check, "default stage did not run the native check")
    need(output.read_bytes() == original_output, "default stage changed managed metadata")
    write = [prek, "run", "citesync-write", "--hook-stage", "manual", "--all-files", "--color", "never"]
    config = consumer / "citesync.toml"
    original_config = config.read_bytes()
    config.write_text('source = "CITATION.cff"\n', encoding="utf-8")
    call([git, "add", "citesync.toml"], cwd=consumer, env=env)
    rejected = call(write, cwd=consumer, env=env, code=1)
    need("write requires an explicit [managed] table" in rejected, "manual hook did not check for a managed table")
    need(output.read_bytes() == original_output, "manual hook changed unmanaged metadata")
    config.write_bytes(original_config)
    call([git, "add", "citesync.toml"], cwd=consumer, env=env)
    result = call(write, cwd=consumer, env=env, code=1)  # prek reports a modified tracked file.
    need(output.read_bytes() != original_output, f"manual hook did not change managed metadata:\n{result}")
    need(authority.read_bytes() == original_authority, "manual hook changed the authority")
    call([git, "add", "codemeta.json"], cwd=consumer, env=env)
    call(write, cwd=consumer, env=env)
    call([prek, "run", "--all-files", "--color", "never"], cwd=consumer, env=env)
    copies = [path for path in (sandbox / "prek").rglob(binary.name) if path.is_file()]
    need(bool(copies), "no hook environment holds the executable")
    need(all(sha(path.read_bytes()) == sha(binary.read_bytes()) for path in copies), "hooks installed other bytes")


def smoke_wheel(wheel: Path, binary: Path, sandbox: Path, env: dict[str, str], expected: str) -> None:
    """Install from a fresh file index using uvx, never from a source or a remote index."""
    _, version = release_version()
    index = sandbox / "simple" / "citesync"
    index.mkdir(parents=True)
    shutil.copyfile(wheel, index / wheel.name)
    link = f'<a href="{wheel.name}#sha256={sha(wheel.read_bytes())}">{wheel.name}</a>\n'
    (index / "index.html").write_text(link, encoding="ascii")
    cache = sandbox / "uv-cache"
    uvx = tool("uvx")
    if not WINDOWS:
        # Long virtualenv paths can use a portable entry point with these utilities.
        for utility in ("dirname", "realpath"):
            (sandbox / "bin" / utility).symlink_to(tool(utility))
    options = [
        "--no-config",
        "--offline",
        "--no-build",
        "--default-index",
        index.parent.as_uri(),
        "--python",
        sys.executable,
    ]
    installed = call(
        [uvx, *options, f"citesync@{version}", "--version"],
        cwd=sandbox,
        env=env
        | {"UV_CACHE_DIR": str(cache), "UV_TOOL_DIR": str(sandbox / "uv-tools"), "UV_PYTHON_DOWNLOADS": "never"},
    )
    need(installed.strip() == expected, "installed wheel reports a different Cargo version")
    copies = [
        path for path in cache.rglob(binary.name) if path.is_file() and (path.parent.parent / "pyvenv.cfg").is_file()
    ]
    need(bool(copies), "no installed executable found in the isolated uv cache")
    need(all(sha(path.read_bytes()) == sha(binary.read_bytes()) for path in copies), "uv installed different bytes")


def smoke_citation(binary: Path, sandbox: Path, env: dict[str, str]) -> None:
    """Replay the portable capture through the distributed CLI."""
    capture = ROOT / "crates/cli/tests/fixtures/citation-capture.json"
    args = [binary, "cite", "10.12345/Example", "--replay", capture, "--format", "csl-json", "--json"]
    report = json.loads(call(args, cwd=sandbox, env=env))
    need(report["schema_version"] == 1, "citation replay has the wrong report version")
    need(report["work"]["record"]["name"] == "Lens Calibration", "citation replay returned a different work")
    manifest = json.loads(capture.read_bytes())["manifest"]
    need(report["provenance"]["responses"] == manifest["responses"], "citation replay changed response provenance")


def smoke(directory: Path, target: str, *, local_linux: bool) -> None:
    """Run both packages and hooks on the target operating system."""
    wheel, wheel_binary, _ = read_wheel(directory, target, local_linux=local_linux)
    archive = archive_path(directory, target)
    sbom = directory / f"{archive.name}.cdx.json"
    checksum_file, expected_sums = sums(directory, target, (wheel, archive, sbom))
    need(checksum_file.read_bytes() == expected_sums.encode("ascii"), "artifact checksums do not match")
    version, _ = release_version()
    expected = f"citesync {version}"
    with tempfile.TemporaryDirectory(prefix="citesync-dist-") as tmp:
        sandbox = Path(tmp)
        bins = sandbox / "bin"
        bins.mkdir()
        env = clean_environment([bins])
        for command in ["cargo", "rustc", "python", "python3", "cc", "gcc", "clang", "cl"]:
            need(shutil.which(command, path=env["PATH"]) is None, f"{command} is visible during the smoke test")
        binary = unpack_archive(archive, executable_name(target), bins)
        need(sha(binary.read_bytes()) == sha(wheel_binary), "native archive and wheel executables differ")
        need(call([binary, "--version"], cwd=sandbox, env=env).strip() == expected, "native archive version differs")
        smoke_citation(binary, sandbox, env)
        smoke_wheel(wheel, binary, sandbox, env, expected)
        smoke_hooks(binary, sandbox, env)
        print(f"{target}: {expected}, verified executable SHA-256 {sha(wheel_binary)}")


def main() -> None:
    """Handle a pack or smoke command."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("pack", "smoke"))
    parser.add_argument("directory", type=Path, help="directory with the freshly built wheel")
    parser.add_argument("target", choices=PLATFORMS, help="Rust target of the wheel")
    parser.add_argument("--local-linux", action="store_true", help="allow a non-PyPI Linux wheel tag for this proof")
    args = parser.parse_args()
    action = pack if args.command == "pack" else smoke
    try:
        action(args.directory, args.target, local_linux=args.local_linux)
    except (OSError, ValueError, zipfile.BadZipFile, tarfile.TarError, KeyError) as error:
        parser.exit(3, f"error: {error}\n")


if __name__ == "__main__":
    main()
