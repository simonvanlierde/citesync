"""Test the candidate by name and through both exact-revision Git hooks."""

# ruff: noqa: INP001, PLR2004, S101, T201

import hashlib
import json
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path

from ruamel.yaml import YAML

EXE = ".exe" if os.name == "nt" else ""
CLI = f"citesync{EXE}"


def _call(
    *args: Path | str, cwd: Path, env: dict[str, str] | None = None, code: int = 0
) -> subprocess.CompletedProcess[bytes]:
    argv = [os.fspath(arg) for arg in args]
    print(f"{cwd} $ {argv!r}", flush=True)
    proc = subprocess.run(argv, cwd=cwd, env=env, capture_output=True, check=False)  # noqa: S603
    for stream in (proc.stdout, proc.stderr):
        if stream:
            print(stream.decode("utf-8", errors="backslashreplace").rstrip(), flush=True)
    print(f"exit {proc.returncode} (expected {code})", flush=True)
    assert proc.returncode == code, proc
    return proc


def _find(name: str) -> Path:
    found = shutil.which(name)
    assert found, f"{name} must be on the initial PATH"
    return Path(found).absolute()


def _verify_binary(state: Path, name: str, digest: str, *, cached: bool = False) -> None:
    binaries = list(state.glob(f"**/citesync/{name}"))
    assert binaries
    if not cached:
        assert len(binaries) == 1, binaries
    assert all(hashlib.sha256(path.read_bytes()).hexdigest() == digest for path in binaries)
    print(f"Verified Rust executable SHA-256: {digest}", flush=True)


def _same_text(
    actual: subprocess.CompletedProcess[bytes], expected: subprocess.CompletedProcess[bytes], engine: bytes
) -> None:
    trace, _, stderr = actual.stderr.partition(b"\n")
    assert trace.rstrip(b"\r") == b"citesync preview: " + engine, actual
    assert (actual.returncode, actual.stdout, stderr) == (expected.returncode, expected.stdout, expected.stderr), (
        actual,
        expected,
    )


def _hook_text(output: bytes, expected: subprocess.CompletedProcess[bytes]) -> None:
    # prek indents every line of the hook's captured output by two spaces.
    block = b"\n".join(b"  " + line for line in expected.stdout.splitlines())
    assert b"\n" + block + b"\n" in output.replace(b"\r\n", b"\n"), (output, expected)


def _main() -> None:  # noqa: C901, PLR0915
    if not __debug__:
        sys.exit("Run the smoke test without -O or PYTHONOPTIMIZE.")
    expected_head, *paths = sys.argv[1:]
    remote = os.environ["CITESYNC_PROOF_REMOTE"]
    checkout, binary, index, run = (Path(arg).resolve() for arg in paths)
    run.mkdir()  # A previous success must not warm either install path.
    fixture = run / "consumer"
    fixture.mkdir()
    tools = run / "tools"
    tools.mkdir()
    uv, prek, git = map(_find, ("uv", "prek", "git"))
    assert _call(git, "rev-parse", "HEAD", cwd=checkout).stdout.decode().strip() == expected_head
    assert not _call(git, "status", "--porcelain", "--untracked-files=no", cwd=checkout).stdout
    print(platform.platform(), flush=True)
    _call(uv, "--version", cwd=fixture)
    _call(prek, "--version", cwd=fixture)
    _call(git, "--version", cwd=fixture)
    pythons = {
        version: Path(
            os.fsdecode(_call(uv, "python", "find", "--offline", "--no-project", version, cwd=fixture).stdout.strip())
        )
        for version in ("3.13", "3.14")
    }

    # Keep Git for Windows in its install tree so its DLLs and helper programs remain available.
    path = [tools]
    if EXE:
        path.extend((git.parent, pythons["3.14"].parent))
    else:
        (tools / "git").symlink_to(git)
        (tools / "python3.14").symlink_to(pythons["3.14"])
        # uv uses these utilities in its portable entry point when the shebang is too long.
        for utility in ("dirname", "realpath"):
            (tools / utility).symlink_to(_find(utility))
    for name, executable in (("uv", uv), ("prek", prek)):
        if EXE:
            shutil.copy2(executable, tools / f"{name}{EXE}")
        else:
            (tools / name).symlink_to(executable)
    env = {
        key: value
        for key, value in os.environ.items()
        if not key.upper().startswith(("UV_", "PREK_", "GIT_", "PYTHON", "CITESYNC_PREVIEW_", "CITESYNC_ENGINE"))
        and key.upper() not in {"VIRTUAL_ENV", "CONDA_PREFIX", "PATH", "CC", "CXX", "RUSTC", "CARGO"}
    } | {
        "PATH": os.pathsep.join(map(str, path)),
        "UV_OFFLINE": "1",
        "UV_NO_CONFIG": "1",
        "UV_PYTHON_DOWNLOADS": "never",
        "UV_PYTHON": str(pythons["3.14"]),
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_CONFIG_GLOBAL": os.devnull,
    }
    print(f"Consumer PATH: {env['PATH']}", flush=True)
    for name in ("cargo", "rustc", "cc", "gcc", "clang", "cl", "xcrun"):
        assert shutil.which(name, path=env["PATH"]) is None, name
    uv, prek = tools / f"uv{EXE}", tools / f"prek{EXE}"

    cff = b"# Source citation.\ncff-version: 1.2.0\nmessage: Cite this.\ntitle: 'Clock study'\n"
    clean = (
        b'{\r\n  "@context": "https://w3id.org/codemeta/4.0",\r\n'
        b'  "@type": "SoftwareSourceCode",\r\n  "name": "Clock study"\r\n}\r\n'
    )
    stale = clean.replace(b"Clock study", b"Old clocks")
    meta = fixture / "codemeta.json"
    sample = {"CITATION.cff": cff, meta.name: clean, "README.md": b"Read-only hook fixture.\n"}
    for name, body in sample.items():
        (fixture / name).write_bytes(body)

    def snapshot() -> dict[str, bytes]:
        return {name: (fixture / name).read_bytes() for name in sample}

    def consume(
        *args: Path | str, code: int = 0, environment: dict[str, str] = env
    ) -> subprocess.CompletedProcess[bytes]:
        return _call(*args, cwd=fixture, env=environment, code=code)

    consume(git, "-c", "init.templateDir=", "init", "-q")
    consume(git, "config", "core.autocrlf", "false")
    consume(git, "add", "--", *sample)
    reference = Path(sys.executable).with_name(CLI)
    clean_check = consume(reference, "check")
    meta.write_bytes(stale)
    dirty = snapshot()
    stale_check = consume(reference, "check", code=1)
    expected_report = json.loads(consume(reference, "check", "--json", code=1).stdout)
    first_write = consume(reference, "write")
    expected_bytes = snapshot()
    assert expected_bytes == sample
    assert expected_bytes != dirty
    second_write = consume(reference, "write")
    assert snapshot() == expected_bytes

    digest = hashlib.sha256(binary.read_bytes()).hexdigest()
    print(f"Built Rust binary SHA-256: {digest}", flush=True)
    candidate = env | {"CITESYNC_PREVIEW_TRACE": "1", "UV_OFFLINE": "0", "UV_INDEX": index.as_uri()}
    for version, python in pythons.items():
        install = run / f"tool-{version}"
        tool_env = candidate | {
            "UV_PYTHON": str(python),
            "UV_CACHE_DIR": str(install / "uv-cache"),
            "UV_TOOL_DIR": str(install / "state"),
            "UV_TOOL_BIN_DIR": str(install / "bin"),
        }
        assert not install.exists()
        consume(uv, "tool", "install", "citesync", environment=tool_env)
        command = install / "bin" / CLI
        _verify_binary(install / "state", binary.name, digest)
        consume(command, "--version", environment=tool_env)
        _same_text(consume(command, "check", environment=tool_env), clean_check, b"rust")
        meta.write_bytes(stale)
        _same_text(consume(command, "check", code=1, environment=tool_env), stale_check, b"rust")
        assert snapshot() == dirty
        report = consume(command, "check", "--json", code=1, environment=tool_env)
        assert b"citesync preview: python" in report.stderr
        assert json.loads(report.stdout) == expected_report
        _same_text(consume(command, "write", environment=tool_env), first_write, b"rust")
        assert snapshot() == expected_bytes
        _same_text(consume(command, "write", environment=tool_env), second_write, b"rust")
        assert snapshot() == expected_bytes
        silent = tool_env | {"CITESYNC_PREVIEW_TRACE": "0"}
        check = consume(command, "check", environment=silent)
        assert (check.stdout, check.stderr) == (clean_check.stdout, clean_check.stderr)
        off = tool_env | {"CITESYNC_ENGINE": "python"}
        _same_text(consume(command, "check", environment=off), clean_check, b"python")

        # Check accepts this layout, but the write preview cannot prove a unique diff.
        unaligned = stale.replace(b"{\r\n", b"{\r\n\r\n\r\n")
        meta.write_bytes(unaligned)
        unaligned_check = consume(reference, "check", code=1)
        _same_text(consume(command, "check", code=1, environment=tool_env), unaligned_check, b"python")
        assert meta.read_bytes() == unaligned

        # A layout the named planner refuses, but the Python writer can handle.
        (fixture / "CITATION.cff").write_bytes(cff.replace(b"'Clock study'", b"&title 'Clock study'"))
        meta.write_bytes(stale)
        declined_check = consume(reference, "check", code=1)
        _same_text(consume(command, "check", code=1, environment=tool_env), declined_check, b"python")
        assert snapshot()[meta.name] == stale
        declined_write = consume(reference, "write")
        fallback_bytes = snapshot()
        meta.write_bytes(stale)
        _same_text(consume(command, "write", environment=tool_env), declined_write, b"python")
        assert snapshot() == fallback_bytes
        (fixture / "CITATION.cff").write_bytes(cff)

    def check_hooks(config_repo: dict, mode: str, install_env: dict[str, str], *, native: bool) -> None:  # noqa: PLR0915
        config_path = run / f"{mode}-hooks.json"
        config_path.write_text(json.dumps({"repos": [config_repo]}), encoding="utf-8")
        meta.write_bytes(clean)
        for hook_id in ("citesync", "citesync-write"):
            state = run / mode / hook_id
            hook_env = install_env | {"PREK_HOME": str(state / "prek"), "UV_CACHE_DIR": str(state / "uv-cache")}
            assert not state.exists()

            def hook_run(*args: str, code: int = 0, environment: dict[str, str] = hook_env) -> bytes:
                proc = consume(prek, "run", "--config", config_path, *args, code=code, environment=environment)
                return proc.stdout + proc.stderr

            if hook_id == "citesync":
                result = hook_run("--all-files", "--verbose")
                assert b"Passed" in result
                assert b"citesync-write" not in result
                _hook_text(result, clean_check)
                assert b"Skipped" in hook_run("citesync", "--files", "README.md")
                meta.write_bytes(stale)
                result = hook_run("--all-files", "--verbose", code=1)
                assert (b"citesync preview: rust" in result) == native
                _hook_text(result, stale_check)
                assert snapshot() == dirty
            else:
                manual = ("citesync-write", "--stage", "manual", "--all-files", "--verbose")
                result = hook_run(*manual, code=1)
                assert b"files were modified" in result
                assert (b"citesync preview: rust" in result) == native
                _hook_text(result, first_write)
                assert snapshot() == expected_bytes
                result = hook_run(*manual)
                assert b"Passed" in result
                _hook_text(result, second_write)
                assert snapshot() == expected_bytes
            if native:
                # The same install must decline before it touches a BOM or an anchor.
                source = fixture / "CITATION.cff"
                source.write_bytes(b"\xef\xbb\xbf" + cff.replace(b"'Clock study'", b"&title 'Clock study'"))
                meta.write_bytes(stale)
                before = snapshot()
                if hook_id == "citesync":
                    expected = consume(reference, "check", code=1)
                    declined = hook_run("citesync", "--all-files", "--verbose", code=1)
                    assert snapshot() == before
                else:
                    expected = consume(reference, "write")
                    fallback = snapshot()
                    meta.write_bytes(stale)
                    declined = hook_run(*manual, code=1)
                    assert snapshot() == fallback
                    assert fallback["CITATION.cff"] == before["CITATION.cff"]
                assert b"citesync preview: python" in declined
                assert b"citesync preview: rust" not in declined
                _hook_text(declined, expected)
                source.write_bytes(cff)
                meta.write_bytes(stale if hook_id == "citesync" else clean)
            scripts = "Scripts" if EXE else "bin"
            installed = [
                cfg.with_name(scripts) / CLI
                for cfg in (state / "prek").rglob("pyvenv.cfg")
                if (cfg.with_name(scripts) / CLI).is_file()
            ]
            assert len(installed) == 1, installed
            if native:
                # The Git-installed package is pure. uv resolves the exact published-style wheel.
                assert not list((state / "prek").glob(f"**/citesync/{binary.name}"))
                _verify_binary(state / "uv-cache", binary.name, digest, cached=True)
            else:
                assert not list((state / "prek").glob(f"**/citesync/{binary.name}"))
            print(f"Verified cached {mode} {hook_id} entry point: {installed[0]}", flush=True)

    hooks = YAML(typ="safe").load(checkout / ".pre-commit-hooks.yaml")
    assert [hook["id"] for hook in hooks] == ["citesync", "citesync-write"]
    config = {"repo": remote, "rev": expected_head, "hooks": [{"id": hook["id"]} for hook in hooks]}
    online = env | {"UV_OFFLINE": "0"}
    check_hooks(config, "remote-python", online | {"CITESYNC_ENGINE": "python"}, native=False)
    check_hooks(config, "remote-candidate", candidate, native=True)
    print("PASS: named tool install and both cold remote Git hooks, with Python fallback and byte parity")


if __name__ == "__main__":
    _main()
