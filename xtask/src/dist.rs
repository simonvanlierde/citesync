//! Pack or smoke-test the wheel and native archive for one Rust target.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use regex::Regex;
use serde_json::Value;

use crate::{Result, need, read, sha256_hex, write};

pub const PLATFORMS: [(&str, &str); 6] = [
    ("x86_64-unknown-linux-gnu", "manylinux_2_28_x86_64"),
    ("aarch64-unknown-linux-gnu", "manylinux_2_28_aarch64"),
    ("x86_64-apple-darwin", "macosx_11_0_x86_64"),
    ("aarch64-apple-darwin", "macosx_11_0_arm64"),
    ("x86_64-pc-windows-msvc", "win_amd64"),
    ("aarch64-pc-windows-msvc", "win_arm64"),
];
const LICENSE_FILES: [&str; 2] = ["LICENSE", "NOTICE"];
const WINDOWS: bool = cfg!(windows);
const DEV_NULL: &str = if WINDOWS { "nul" } else { "/dev/null" };

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Action {
    /// Copy the wheel's executable into the native archive and write the checksums.
    Pack,
    /// Install both packages and run the executable and the hooks with no Rust or Python on PATH.
    Smoke,
}

pub fn run(
    root: &Path,
    action: Action,
    directory: &Path,
    target: &str,
    local_linux: bool,
) -> Result<()> {
    let dist = Dist {
        root,
        directory,
        target,
    };
    match action {
        Action::Pack => dist.pack(local_linux),
        Action::Smoke => dist.smoke(local_linux),
    }
}

/// The CLI version and its equivalent Python package version.
pub fn release_version(root: &Path) -> Result<(String, String)> {
    let version = crate::cargo_version(root)?;
    let pattern = Regex::new(r"^(\d+\.\d+\.\d+)(?:-(alpha|beta|rc)\.(\d+))?$")?;
    let found = pattern
        .captures(&version)
        .ok_or_else(|| format!("Cargo version {version:?} has no supported wheel equivalent"))?;
    let mut release = found[1].to_owned();
    if let (Some(stage), Some(number)) = (found.get(2), found.get(3)) {
        let short = match stage.as_str() {
            "alpha" => "a",
            "beta" => "b",
            _ => "rc",
        };
        release = format!("{release}{short}{}", number.as_str());
    }
    Ok((version, release))
}

fn executable_name(target: &str) -> &'static str {
    if target.ends_with("-windows-msvc") {
        "citesync.exe"
    } else {
        "citesync"
    }
}

/// The first value of each header in a wheel's METADATA, and every Requires-Dist.
fn metadata_headers(text: &str) -> (BTreeMap<String, String>, Vec<String>) {
    let mut first = BTreeMap::new();
    let mut requires = Vec::new();
    for line in text.lines().take_while(|line| !line.is_empty()) {
        if line.starts_with([' ', '\t']) {
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("Requires-Dist") {
                requires.push(value.trim().to_owned());
            }
            first
                .entry(name.to_ascii_lowercase())
                .or_insert_with(|| value.trim().to_owned());
        }
    }
    (first, requires)
}

/// Look a command up on `path`, as `shutil.which` does.
fn which(command: &str, path: &OsStr) -> Option<PathBuf> {
    let extensions: Vec<String> = if WINDOWS {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_owned())
            .split(';')
            .map(str::to_owned)
            .chain([String::new()])
            .collect()
    } else {
        vec![String::new()]
    };
    std::env::split_paths(path).find_map(|directory| {
        extensions
            .iter()
            .map(|extension| directory.join(format!("{command}{extension}")))
            .find(|candidate| candidate.is_file())
    })
}

/// An absolute tool path, so the tool works on a restricted PATH.
fn tool(command: &str) -> Result<PathBuf> {
    let path = which(command, &std::env::var_os("PATH").unwrap_or_default())
        .ok_or_else(|| format!("{command} is required for the packaging smoke test"))?;
    Ok(std::path::absolute(path)?)
}

/// A file URI, as `Path.as_uri` writes it.
fn file_uri(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let encoded: String = text
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~/:".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect();
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

type Env = BTreeMap<OsString, OsString>;

/// Pass only operating-system variables needed by the test programs.
fn clean_environment(path: &[PathBuf]) -> Result<Env> {
    const ALLOWED: [&str; 11] = [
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
    ];
    let mut env: Env = std::env::vars_os()
        .filter(|(key, _)| ALLOWED.contains(&key.to_string_lossy().to_uppercase().as_str()))
        .collect();
    env.insert("PATH".into(), std::env::join_paths(path)?);
    env.insert("GIT_CONFIG_NOSYSTEM".into(), "1".into());
    env.insert("GIT_CONFIG_GLOBAL".into(), DEV_NULL.into());
    Ok(env)
}

/// Run a program, check its exit code and return its stdout.
fn call<S: AsRef<OsStr>>(argv: &[S], cwd: &Path, env: &Env, code: i32) -> Result<String> {
    let (program, args) = argv.split_first().ok_or("no program to run")?;
    let output = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(env)
        .output()
        .map_err(|error| format!("{}: {error}", Path::new(program).display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    need(
        output.status.code() == Some(code),
        format!(
            "{} exited {}, expected {code}\n{stdout}{}",
            Path::new(program)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy(),
            output
                .status
                .code()
                .map_or_else(|| output.status.to_string(), |code| code.to_string()),
            String::from_utf8_lossy(&output.stderr),
        ),
    )?;
    Ok(stdout)
}

fn same_bytes(copies: &[PathBuf], binary: &[u8]) -> Result<bool> {
    let expected = sha256_hex(binary);
    for path in copies {
        if sha256_hex(&read(path)?) != expected {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Write files into a tar.gz or ZIP archive with fixed metadata, in the given order.
fn pack_archive(output: &Path, files: &[(&str, Vec<u8>)], exe: &str) -> Result<()> {
    let stream =
        std::fs::File::create(output).map_err(|error| format!("{}: {error}", output.display()))?;
    if output
        .extension()
        .is_some_and(|extension| extension == "zip")
    {
        let mut archive = zip::ZipWriter::new(stream);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            archive.start_file(*name, options)?;
            archive.write_all(data)?;
        }
        archive.finish()?;
        return Ok(());
    }
    let zipped = flate2::GzBuilder::new()
        .mtime(0)
        .write(stream, flate2::Compression::best());
    let mut archive = tar::Builder::new(zipped);
    for (name, data) in files {
        let mut header = tar::Header::new_ustar();
        header.set_mode(if *name == exe { 0o755 } else { 0o644 });
        header.set_size(u64::try_from(data.len())?);
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_entry_type(tar::EntryType::Regular);
        archive.append_data(&mut header, name, data.as_slice())?;
    }
    archive.into_inner()?.finish()?;
    Ok(())
}

struct Dist<'a> {
    root: &'a Path,
    directory: &'a Path,
    target: &'a str,
}

impl Dist<'_> {
    fn license(&self, name: &str) -> Result<Vec<u8>> {
        read(&self.root.join(name))
    }

    /// The wheel, its executable and its dependency inventory.
    fn read_wheel(&self, local_linux: bool) -> Result<(PathBuf, Vec<u8>, Vec<u8>)> {
        let (cargo_version, version) = release_version(self.root)?;
        let reference = std::env::var("GITHUB_REF").unwrap_or_default();
        if reference.starts_with("refs/tags/") {
            need(
                reference == format!("refs/tags/v{cargo_version}"),
                "release tag does not match the Cargo CLI version",
            )?;
        }
        let mut platform = PLATFORMS
            .iter()
            .find(|(target, _)| *target == self.target)
            .map(|(_, platform)| (*platform).to_owned())
            .ok_or_else(|| format!("unknown target {}", self.target))?;
        if local_linux {
            need(
                self.target.ends_with("-linux-gnu"),
                "--local-linux requires a Linux GNU target",
            )?;
            platform = format!(
                "linux_{}",
                self.target.split('-').next().unwrap_or_default()
            );
        }
        let wheel_name = format!("citesync-{version}-py3-none-{platform}.whl");
        let wheels: BTreeSet<_> = std::fs::read_dir(self.directory)
            .map_err(|error| format!("{}: {error}", self.directory.display()))?
            .filter_map(|entry| entry.ok().map(|entry| entry.file_name()))
            .filter(|name| {
                Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension == "whl")
            })
            .collect();
        need(
            wheels == BTreeSet::from([OsString::from(&wheel_name)]),
            format!("expected exactly {wheel_name}"),
        )?;
        let wheel = self.directory.join(&wheel_name);
        let distribution = format!("citesync-{version}");
        let script = format!(
            "{distribution}.data/scripts/{}",
            executable_name(self.target)
        );
        let metadata_dir = format!("{distribution}.dist-info/");
        let mut bundle = zip::ZipArchive::new(std::fs::File::open(&wheel)?)?;
        let names = bundle
            .file_names()
            .map(|name| name.map(std::borrow::Cow::into_owned))
            .collect::<Result<Vec<String>, _>>()?;
        let mut entry = |name: &str| -> Result<Vec<u8>> {
            let mut data = Vec::new();
            bundle.by_name(name)?.read_to_end(&mut data)?;
            Ok(data)
        };
        need(
            names.iter().collect::<BTreeSet<_>>().len() == names.len(),
            "wheel has duplicate paths",
        )?;
        need(
            names
                .iter()
                .all(|name| *name == script || name.starts_with(&metadata_dir)),
            "wheel contains extra code",
        )?;
        let metadata = String::from_utf8(entry(&format!("{metadata_dir}METADATA"))?)?;
        let (headers, requires) = metadata_headers(&metadata);
        need(
            headers.get("name").map(String::as_str) == Some("citesync")
                && headers.get("version") == Some(&version),
            "wheel metadata version mismatch",
        )?;
        need(requires.is_empty(), "wheel declares runtime dependencies")?;
        for file in LICENSE_FILES {
            need(
                entry(&format!("{metadata_dir}licenses/{file}"))? == self.license(file)?,
                format!("wheel has a different {file}"),
            )?;
        }
        let inventory = entry(&format!("{metadata_dir}sboms/citesync.cyclonedx.json"))?;
        let sbom: Value = serde_json::from_slice(&inventory)?;
        need(
            sbom["bomFormat"] == "CycloneDX"
                && sbom["components"]
                    .as_array()
                    .is_some_and(|components| !components.is_empty()),
            "wheel has no CycloneDX component inventory",
        )?;
        let binary = entry(&script)?;
        Ok((wheel, binary, inventory))
    }

    fn archive_path(&self) -> Result<PathBuf> {
        let (version, _) = release_version(self.root)?;
        let suffix = if self.target.ends_with("-windows-msvc") {
            "zip"
        } else {
            "tar.gz"
        };
        Ok(self
            .directory
            .join(format!("citesync-{version}-{}.{suffix}", self.target)))
    }

    /// Hashes for the artifact set, not just its executable.
    fn sums(&self, paths: &[&Path]) -> Result<(PathBuf, String)> {
        let mut content = String::new();
        for path in paths {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            content.push_str(&format!("{}  {name}\n", sha256_hex(&read(path)?)));
        }
        Ok((
            self.directory.join(format!("SHA256SUMS-{}", self.target)),
            content,
        ))
    }

    /// Create the verified asset set from the built wheel.
    fn pack(&self, local_linux: bool) -> Result<()> {
        let (wheel, binary, inventory) = self.read_wheel(local_linux)?;
        let archive = self.archive_path()?;
        let exe = executable_name(self.target);
        let mut files = vec![(exe, binary.clone())];
        for file in LICENSE_FILES {
            files.push((file, self.license(file)?));
        }
        pack_archive(&archive, &files, exe)?;
        let mut sbom_name = archive.file_name().unwrap_or_default().to_os_string();
        sbom_name.push(".cdx.json");
        let sbom = self.directory.join(sbom_name);
        write(&sbom, inventory)?;
        let (checksums, content) = self.sums(&[&wheel, &archive, &sbom])?;
        write(&checksums, content)?;
        println!("{}: {exe} SHA-256 {}", self.target, sha256_hex(&binary));
        Ok(())
    }

    /// Extract only the known regular files and verify their modes and text.
    fn unpack_archive(&self, archive: &Path, exe: &str, directory: &Path) -> Result<PathBuf> {
        let expected: BTreeSet<&str> = [exe].into_iter().chain(LICENSE_FILES).collect();
        let mut files = BTreeMap::new();
        if archive
            .extension()
            .is_some_and(|extension| extension == "zip")
        {
            let mut bundle = zip::ZipArchive::new(std::fs::File::open(archive)?)?;
            let mut names = bundle
                .file_names()
                .map(|name| name.map(std::borrow::Cow::into_owned))
                .collect::<Result<Vec<String>, _>>()?;
            names.sort_unstable();
            need(
                names
                    .iter()
                    .map(String::as_str)
                    .eq(expected.iter().copied()),
                "unexpected files in ZIP",
            )?;
            for name in &expected {
                let mut data = Vec::new();
                bundle.by_name(name)?.read_to_end(&mut data)?;
                files.insert((*name).to_owned(), data);
            }
        } else {
            let stream = flate2::read::GzDecoder::new(std::fs::File::open(archive)?);
            let mut bundle = tar::Archive::new(stream);
            let mut names = Vec::new();
            for member in bundle.entries()? {
                let mut member = member?;
                let name = String::from_utf8_lossy(&member.path_bytes()).into_owned();
                need(
                    member.header().entry_type() == tar::EntryType::Regular,
                    "expected a regular file in tar archive",
                )?;
                if name == exe {
                    need(
                        member.header().mode()? == 0o755,
                        "native archive executable has the wrong mode",
                    )?;
                }
                let mut data = Vec::new();
                member.read_to_end(&mut data)?;
                names.push(name.clone());
                files.insert(name, data);
            }
            names.sort_unstable();
            need(
                names.iter().map(String::as_str).collect::<Vec<_>>()
                    == expected.iter().copied().collect::<Vec<_>>(),
                "unexpected files in tar archive",
            )?;
        }
        for name in LICENSE_FILES {
            need(
                files.get(name) == Some(&self.license(name)?),
                format!("native archive has a different {name}"),
            )?;
            write(&directory.join(name), &files[name])?;
        }
        let binary = directory.join(exe);
        write(&binary, &files[exe])?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755))?;
        }
        Ok(binary)
    }

    /// Replay the portable capture through the distributed CLI.
    fn smoke_citation(&self, binary: &Path, sandbox: &Path, env: &Env) -> Result<()> {
        let capture = self
            .root
            .join("crates/cli/tests/fixtures/citation-capture.json");
        let args: [&OsStr; 8] = [
            binary.as_os_str(),
            "cite".as_ref(),
            "10.12345/Example".as_ref(),
            "--replay".as_ref(),
            capture.as_os_str(),
            "--format".as_ref(),
            "csl-json".as_ref(),
            "--json".as_ref(),
        ];
        let report: Value = serde_json::from_str(&call(&args, sandbox, env, 0)?)?;
        need(
            report["schema_version"] == 1,
            "citation replay has the wrong report version",
        )?;
        need(
            report["work"]["record"]["name"] == "Lens Calibration",
            "citation replay returned a different work",
        )?;
        let manifest: Value = serde_json::from_slice(&read(&capture)?)?;
        need(
            report["provenance"]["responses"] == manifest["manifest"]["responses"],
            "citation replay changed response provenance",
        )
    }

    /// Install from a fresh file index using uvx, never from a source or a remote index.
    fn smoke_wheel(
        &self,
        wheel: &Path,
        binary: &Path,
        python: &Path,
        sandbox: &Path,
        env: &Env,
        expected: &str,
    ) -> Result<()> {
        let (_, version) = release_version(self.root)?;
        let index = sandbox.join("simple/citesync");
        std::fs::create_dir_all(&index)?;
        let wheel_name = wheel.file_name().unwrap_or_default().to_string_lossy();
        std::fs::copy(wheel, index.join(&*wheel_name))?;
        let link = format!(
            "<a href=\"{wheel_name}#sha256={}\">{wheel_name}</a>\n",
            sha256_hex(&read(wheel)?)
        );
        write(&index.join("index.html"), link)?;
        let cache = sandbox.join("uv-cache");
        let uvx = tool("uvx")?;
        #[cfg(unix)]
        for utility in ["dirname", "realpath"] {
            // Long virtualenv paths can use a portable entry point with these utilities.
            std::os::unix::fs::symlink(tool(utility)?, sandbox.join("bin").join(utility))?;
        }
        let simple = file_uri(&sandbox.join("simple"));
        let package = format!("citesync@{version}");
        let argv: [&OsStr; 10] = [
            uvx.as_os_str(),
            "--no-config".as_ref(),
            "--offline".as_ref(),
            "--no-build".as_ref(),
            "--default-index".as_ref(),
            simple.as_ref(),
            "--python".as_ref(),
            python.as_os_str(),
            package.as_ref(),
            "--version".as_ref(),
        ];
        let mut env = env.clone();
        env.insert("UV_CACHE_DIR".into(), cache.clone().into());
        env.insert("UV_TOOL_DIR".into(), sandbox.join("uv-tools").into());
        env.insert("UV_PYTHON_DOWNLOADS".into(), "never".into());
        let installed = call(&argv, sandbox, &env, 0)?;
        need(
            installed.trim() == expected,
            "installed wheel reports a different Cargo version",
        )?;
        let name = binary.file_name().unwrap_or_default();
        let copies: Vec<PathBuf> = crate::walk(&cache)?
            .into_iter()
            .filter(|path| {
                path.file_name() == Some(name)
                    && path
                        .parent()
                        .and_then(Path::parent)
                        .is_some_and(|venv| venv.join("pyvenv.cfg").is_file())
            })
            .collect();
        need(
            !copies.is_empty(),
            "no installed executable found in the isolated uv cache",
        )?;
        need(
            same_bytes(&copies, &read(binary)?)?,
            "uv installed different bytes",
        )
    }

    /// Create two test repositories without network traffic or global Git settings.
    fn setup_consumer(&self, base: &Path, git: &Path, env: &Env) -> Result<PathBuf> {
        let hooks = base.join("hooks");
        let consumer = base.join("consumer");
        for repo in [&hooks, &consumer] {
            std::fs::create_dir(repo)?;
            call(
                &[git.as_os_str(), "init".as_ref(), "--quiet".as_ref()],
                repo,
                env,
                0,
            )?;
        }
        // The hook package pins the wheel version in its pyproject.toml.
        let manifests = [".pre-commit-hooks.yaml", "pyproject.toml"];
        for name in manifests {
            std::fs::copy(self.root.join(name), hooks.join(name))?;
        }
        let git_args = |args: &[&str]| -> Vec<OsString> {
            std::iter::once(git.as_os_str().to_owned())
                .chain(args.iter().map(OsString::from))
                .collect()
        };
        let flags = [
            "-c",
            "user.name=Release smoke test",
            "-c",
            "user.email=release@example.org",
            "-c",
            "commit.gpgsign=false",
        ];
        call(
            &git_args(&[&["add"][..], &manifests[..]].concat()),
            &hooks,
            env,
            0,
        )?;
        call(
            &git_args(
                &[
                    &flags[..],
                    &["commit", "--quiet", "-m", "test hook manifest"],
                ]
                .concat(),
            ),
            &hooks,
            env,
            0,
        )?;
        let revision = call(&git_args(&["rev-parse", "HEAD"]), &hooks, env, 0)?;
        let config = format!(
            "repos:\n  - repo: {}\n    rev: {}\n    hooks:\n      - id: citesync\n      - id: citesync-write\n",
            file_uri(&hooks),
            revision.trim()
        );
        write(&consumer.join(".pre-commit-config.yaml"), config)?;
        let fixtures = self.root.join("crates/core/tests/fixtures");
        for name in ["CITATION.cff", "citesync.toml", "codemeta.json"] {
            std::fs::copy(fixtures.join(name), consumer.join(name))?;
        }
        call(
            &git_args(&[
                "add",
                ".pre-commit-config.yaml",
                "CITATION.cff",
                "citesync.toml",
                "codemeta.json",
            ]),
            &consumer,
            env,
            0,
        )?;
        call(
            &git_args(&[&flags[..], &["commit", "--quiet", "-m", "test consumer"]].concat()),
            &consumer,
            env,
            0,
        )?;
        Ok(consumer)
    }

    /// The hooks install the wheel themselves; the check cannot write, and the writer runs only
    /// at the manual stage.
    fn smoke_hooks(&self, binary: &Path, python: &Path, sandbox: &Path, env: &Env) -> Result<()> {
        let (git, prek, uv) = (tool("git")?, tool("prek")?, tool("uv")?);
        let hook_bin = sandbox.join("hook-bin");
        std::fs::create_dir(&hook_bin)?;
        #[cfg(unix)]
        for command in [&git, &uv] {
            std::os::unix::fs::symlink(
                command,
                hook_bin.join(command.file_name().unwrap_or_default()),
            )?;
        }
        // citesync stays off PATH. prek builds the hook package with setuptools from PyPI and
        // takes citesync only from the file index, which uv searches first.
        let mut path = vec![hook_bin, python.parent().unwrap_or(python).to_path_buf()];
        if WINDOWS {
            path.extend(
                [&git, &uv].map(|command| command.parent().unwrap_or(command).to_path_buf()),
            );
        }
        let mut env = env.clone();
        env.insert("PATH".into(), std::env::join_paths(&path)?);
        env.insert("PREK_HOME".into(), sandbox.join("prek").into());
        env.insert("UV_CACHE_DIR".into(), sandbox.join("uv-cache").into());
        env.insert("UV_INDEX".into(), file_uri(&sandbox.join("simple")).into());
        env.insert("UV_NO_BUILD_PACKAGE".into(), "citesync".into());
        env.insert("UV_PYTHON_DOWNLOADS".into(), "never".into());
        let name = binary.file_name().unwrap_or_default().to_string_lossy();
        need(
            which(name.trim_end_matches(".exe"), &env[OsStr::new("PATH")]).is_none(),
            "citesync is visible to the hooks",
        )?;
        let consumer = self.setup_consumer(sandbox, &git, &env)?;
        let output = consumer.join("codemeta.json");
        let authority = consumer.join("CITATION.cff");
        let (original_output, original_authority) = (read(&output)?, read(&authority)?);
        let prek_args = |args: &[&str]| -> Vec<OsString> {
            std::iter::once(prek.as_os_str().to_owned())
                .chain(args.iter().map(OsString::from))
                .collect()
        };
        let check = prek_args(&["run", "--all-files", "--color", "never"]);
        let write_hook = prek_args(&[
            "run",
            "citesync-write",
            "--hook-stage",
            "manual",
            "--all-files",
            "--color",
            "never",
        ]);
        let add = |name: &str| -> Vec<OsString> {
            vec![git.as_os_str().to_owned(), "add".into(), name.into()]
        };
        let found = call(&check, &consumer, &env, 1)?;
        need(
            found.contains("export-stale"),
            "default stage did not run the native check",
        )?;
        need(
            read(&output)? == original_output,
            "default stage changed managed metadata",
        )?;
        let config = consumer.join("citesync.toml");
        let original_config = read(&config)?;
        write(&config, "source = \"CITATION.cff\"\n")?;
        call(&add("citesync.toml"), &consumer, &env, 0)?;
        let rejected = call(&write_hook, &consumer, &env, 1)?;
        need(
            rejected.contains("write requires an explicit [managed] table"),
            "manual hook did not check for a managed table",
        )?;
        need(
            read(&output)? == original_output,
            "manual hook changed unmanaged metadata",
        )?;
        write(&config, original_config)?;
        call(&add("citesync.toml"), &consumer, &env, 0)?;
        // prek reports a modified tracked file.
        let result = call(&write_hook, &consumer, &env, 1)?;
        need(
            read(&output)? != original_output,
            format!("manual hook did not change managed metadata:\n{result}"),
        )?;
        need(
            read(&authority)? == original_authority,
            "manual hook changed the authority",
        )?;
        call(&add("codemeta.json"), &consumer, &env, 0)?;
        call(&write_hook, &consumer, &env, 0)?;
        call(&check, &consumer, &env, 0)?;
        let copies: Vec<PathBuf> = crate::walk(&sandbox.join("prek"))?
            .into_iter()
            .filter(|path| path.file_name() == binary.file_name())
            .collect();
        need(
            !copies.is_empty(),
            "no hook environment holds the executable",
        )?;
        need(
            same_bytes(&copies, &read(binary)?)?,
            "hooks installed other bytes",
        )
    }

    /// Run both packages and hooks on the target operating system.
    fn smoke(&self, local_linux: bool) -> Result<()> {
        let (wheel, wheel_binary, _) = self.read_wheel(local_linux)?;
        let archive = self.archive_path()?;
        let mut sbom_name = archive.file_name().unwrap_or_default().to_os_string();
        sbom_name.push(".cdx.json");
        let sbom = self.directory.join(sbom_name);
        let (checksum_file, expected_sums) = self.sums(&[&wheel, &archive, &sbom])?;
        need(
            read(&checksum_file)? == expected_sums.as_bytes(),
            "artifact checksums do not match",
        )?;
        let (version, _) = release_version(self.root)?;
        let expected = format!("citesync {version}");
        // Resolved before PATH is cleaned; UV_PYTHON selects the version.
        let python = PathBuf::from(
            String::from_utf8(
                Command::new(tool("uv")?)
                    .args(["python", "find", "--no-project"])
                    .output()?
                    .stdout,
            )?
            .trim(),
        );
        need(
            python.is_file(),
            "uv python find found no Python for the smoke test",
        )?;
        let temp = tempfile::Builder::new()
            .prefix("citesync-dist-")
            .tempdir()?;
        let sandbox = temp.path();
        let bins = sandbox.join("bin");
        std::fs::create_dir(&bins)?;
        let env = clean_environment(std::slice::from_ref(&bins))?;
        for command in [
            "cargo", "rustc", "python", "python3", "cc", "gcc", "clang", "cl",
        ] {
            need(
                which(command, &env[OsStr::new("PATH")]).is_none(),
                format!("{command} is visible during the smoke test"),
            )?;
        }
        let binary = self.unpack_archive(&archive, executable_name(self.target), &bins)?;
        need(
            sha256_hex(&read(&binary)?) == sha256_hex(&wheel_binary),
            "native archive and wheel executables differ",
        )?;
        need(
            call(
                &[binary.as_os_str(), "--version".as_ref()],
                sandbox,
                &env,
                0,
            )?
            .trim()
                == expected,
            "native archive version differs",
        )?;
        self.smoke_citation(&binary, sandbox, &env)?;
        self.smoke_wheel(&wheel, &binary, &python, sandbox, &env, &expected)?;
        self.smoke_hooks(&binary, &python, sandbox, &env)?;
        println!(
            "{}: {expected}, verified executable SHA-256 {}",
            self.target,
            sha256_hex(&wheel_binary)
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hook_package_requires_the_wheel_of_this_commit() {
        let root = crate::root();
        let (cargo, version) = release_version(&root).unwrap();
        let manifest: toml::Table = crate::read_text(&root.join("pyproject.toml"))
            .unwrap()
            .parse()
            .unwrap();
        let dependencies = manifest["project"]["dependencies"].as_array().unwrap();
        assert_eq!(
            dependencies,
            &vec![toml::Value::from(format!("citesync=={version}"))],
            "set pyproject.toml's dependency to the version in crates/cli/Cargo.toml"
        );
        assert_eq!(
            manifest["project"]["version"].as_str(),
            Some(version.as_str()),
            "set pyproject.toml's version to the version in crates/cli/Cargo.toml"
        );
        let openapi: serde_json::Value = serde_json::from_str(
            &crate::read_text(&root.join("api/rust/openapi-v1.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            openapi["info"]["version"].as_str(),
            Some(cargo.as_str()),
            "set info.version in api/rust/openapi-v1.json to the version in crates/cli/Cargo.toml"
        );
    }

    #[test]
    fn metadata_headers_read_the_first_value_and_every_requirement() {
        let (headers, requires) = metadata_headers(
            "Metadata-Version: 2.4\nName: citesync\nVersion: 0.11.0a1\nRequires-Dist: a\nRequires-Dist: b\n\nName: body\n",
        );
        assert_eq!(headers["name"], "citesync");
        assert_eq!(headers["version"], "0.11.0a1");
        assert_eq!(requires, ["a", "b"]);
    }

    #[test]
    fn archives_round_trip_with_the_executable_mode() {
        let temp = tempfile::tempdir().unwrap();
        let root = crate::root();
        let dist = Dist {
            root: &root,
            directory: temp.path(),
            target: "x86_64-pc-windows-msvc",
        };
        for (exe, name) in [("citesync", "a.tar.gz"), ("citesync.exe", "a.zip")] {
            let mut files = vec![(exe, b"binary".to_vec())];
            for file in LICENSE_FILES {
                files.push((file, std::fs::read(root.join(file)).unwrap()));
            }
            let archive = temp.path().join(name);
            pack_archive(&archive, &files, exe).unwrap();
            let out = temp.path().join(format!("{name}-out"));
            std::fs::create_dir(&out).unwrap();
            let binary = dist.unpack_archive(&archive, exe, &out).unwrap();
            assert_eq!(std::fs::read(binary).unwrap(), b"binary");
            files.push(("extra", Vec::new()));
            pack_archive(&archive, &files, exe).unwrap();
            assert!(dist.unpack_archive(&archive, exe, &out).is_err(), "{name}");
        }
    }

    #[test]
    fn python_versions_follow_cargo_prereleases() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(temp.path().join("crates/cli")).unwrap();
        for (cargo, python) in [
            ("0.11.0", Some("0.11.0")),
            ("0.11.0-alpha.1", Some("0.11.0a1")),
            ("0.11.0-rc.2", Some("0.11.0rc2")),
            ("0.11.0-dev", None),
        ] {
            std::fs::write(
                temp.path().join("crates/cli/Cargo.toml"),
                format!("[package]\nversion = \"{cargo}\"\n"),
            )
            .unwrap();
            assert_eq!(
                release_version(temp.path()).ok().map(|(_, v)| v).as_deref(),
                python,
                "{cargo}"
            );
        }
    }

    #[test]
    fn file_uris_escape_reserved_characters() {
        assert_eq!(file_uri(Path::new("/tmp/a b")), "file:///tmp/a%20b");
    }
}
