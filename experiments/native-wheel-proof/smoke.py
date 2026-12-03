"""Check the native preview and, if requested, the shipped Git install and hooks."""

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


def _main() -> None:  # noqa: C901, PLR0915
    if not __debug__:
        sys.exit("Run the smoke test without -O or PYTHONOPTIMIZE.")
    expected_head, *paths = sys.argv[1:]
    remote = os.environ.get("CITESYNC_PROOF_REMOTE")
    checkout, binary, wheel, run = (Path(arg).resolve() for arg in paths)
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
    for name, executable in (("uv", uv), ("prek", prek)):
        if EXE:
            shutil.copy2(executable, tools / f"{name}{EXE}")
        else:
            (tools / name).symlink_to(executable)
    env = {
        key: value
        for key, value in os.environ.items()
        if not key.upper().startswith(("UV_", "PREK_", "GIT_", "PYTHON"))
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

    cff = b"cff-version: 1.2.0\nmessage: Cite this.\ntitle: Clock study\n"
    clean = (
        b'{\n  "@context": "https://w3id.org/codemeta/4.0",\n'
        b'  "@type": "SoftwareSourceCode",\n  "name": "Clock study"\n}\n'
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
    meta.write_bytes(stale)
    dirty = snapshot()
    reference = Path(sys.executable).with_name(CLI)
    python_check = consume(reference, "check", "--json", code=1)
    expected_report = json.loads(python_check.stdout)
    consume(reference, "write")
    expected_bytes = snapshot()
    assert expected_bytes == sample
    assert expected_bytes != dirty

    digest = hashlib.sha256(binary.read_bytes()).hexdigest()
    print(f"Built Rust binary SHA-256: {digest}", flush=True)
    for version, python in pythons.items():
        install = run / f"tool-{version}"
        tool_env = env | {
            "UV_CACHE_DIR": str(install / "uv-cache"),
            "UV_TOOL_DIR": str(install / "state"),
            "UV_TOOL_BIN_DIR": str(install / "bin"),
        }
        assert not install.exists()
        consume(uv, "tool", "install", "--offline", "--python", python, wheel, environment=tool_env)
        command = install / "bin" / CLI
        assert hashlib.sha256(command.read_bytes()).hexdigest() == digest
        consume(command, "--version")
        consume(command, "check", "--json")
        meta.write_bytes(stale)
        report = json.loads(consume(command, "check", "--json", code=1).stdout)
        assert report.pop("native_scope")
        assert report == expected_report
        assert snapshot() == dirty
        consume(command, "write")
        assert snapshot() == expected_bytes
        consume(command, "write")
        assert snapshot() == expected_bytes

    def check_hooks(config_repo: dict, mode: str, install_env: dict[str, str], *, native: bool) -> None:
        config_path = fixture / f"{mode}-hooks.json"
        config_path.write_text(json.dumps({"repos": [config_repo]}), encoding="utf-8")
        meta.write_bytes(clean)
        for hook_id in ("citesync", "citesync-write"):
            state = run / mode / hook_id
            hook_env = install_env | {"PREK_HOME": str(state / "prek"), "UV_CACHE_DIR": str(state / "uv-cache")}
            assert not state.exists()

            def hook_run(*args: str, code: int = 0, environment: dict[str, str] = hook_env) -> bytes:
                proc = consume(prek, "run", "--config", config_path, *args, code=code, environment=environment)
                return (proc.stdout + proc.stderr).lower()

            if hook_id == "citesync":
                result = hook_run("--all-files")
                assert b"passed" in result
                assert b"citesync write" not in result
                assert b"skipped" in hook_run("citesync", "--files", "README.md")
                meta.write_bytes(stale)
                result = hook_run("--all-files", code=1)
                assert b"old clocks" in result
                assert b"clock study" in result
                assert snapshot() == dirty
            else:
                manual = ("citesync-write", "--stage", "manual", "--all-files")
                assert b"files were modified" in hook_run(*manual, code=1)
                assert snapshot() == expected_bytes
                assert b"passed" in hook_run(*manual)
                assert snapshot() == expected_bytes
            scripts = "Scripts" if EXE else "bin"
            installed = [
                cfg.with_name(scripts) / CLI
                for cfg in (state / "prek").rglob("pyvenv.cfg")
                if (cfg.with_name(scripts) / CLI).is_file()
            ]
            assert len(installed) == 1, installed
            assert (hashlib.sha256(installed[0].read_bytes()).hexdigest() == digest) == native
            print(f"Verified cached {mode} {hook_id} entry point: {installed[0]}", flush=True)

    hooks = YAML(typ="safe").load(checkout / ".pre-commit-hooks.yaml")
    assert [hook["id"] for hook in hooks] == ["citesync", "citesync-write"]
    check_hooks(
        {"repo": "local", "hooks": [h | {"additional_dependencies": [str(wheel)]} for h in hooks]},
        "preview",
        env,
        native=True,
    )
    print("PASS: compiler-free offline installs, two cold hook caches, Python byte parity, and idempotence")
    if remote:
        # Git uses host shell utilities when it clones a remote package.
        online = env | {"UV_OFFLINE": "0", "PATH": os.pathsep.join((env["PATH"], os.environ["PATH"]))}
        install = run / "remote-tool"
        assert not install.exists()
        tool_env = online | {
            "UV_CACHE_DIR": str(install / "uv-cache"),
            "UV_TOOL_DIR": str(install / "state"),
            "UV_TOOL_BIN_DIR": str(install / "bin"),
        }
        source = f"citesync @ git+{remote}@{expected_head}"
        consume(uv, "tool", "install", "--python", pythons["3.14"], source, environment=tool_env)
        command = install / "bin" / CLI
        meta.write_bytes(stale)
        assert json.loads(consume(command, "check", "--json", code=1).stdout) == expected_report
        assert snapshot() == dirty
        consume(command, "write")
        assert snapshot() == expected_bytes
        check_hooks(
            {"repo": remote, "rev": expected_head, "hooks": [{"id": hook["id"]} for hook in hooks]},
            "remote",
            online,
            native=False,
        )
        print("PASS: shipped Python entry point and both cold hooks installed from the exact remote revision")


if __name__ == "__main__":
    _main()
