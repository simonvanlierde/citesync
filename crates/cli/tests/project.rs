use std::fs;
use std::process::Command;

fn run(root: &std::path::Path, command: &str, extra: &[&str]) -> (i32, serde_json::Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
        .args([command, "--json", "--root"])
        .arg(fs::canonicalize(root).unwrap())
        .args(extra)
        .output()
        .unwrap();
    let code = output.status.code().unwrap();
    let value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("{e}: {:?}", String::from_utf8_lossy(&output.stderr)));
    (code, value)
}

const CFF: &[u8] = include_bytes!("../../core/tests/fixtures/CITATION.cff");
const CARGO: &[u8] = include_bytes!("../../core/tests/fixtures/Cargo.toml");
const CONFIG: &[u8] = include_bytes!("../../core/tests/fixtures/citesync.toml");
const OLD: &[u8] = include_bytes!("../../core/tests/fixtures/codemeta.json");

fn fixture(root: &std::path::Path) {
    fs::write(root.join("CITATION.cff"), CFF).unwrap();
    fs::write(root.join("Cargo.toml"), CARGO).unwrap();
    fs::write(root.join("citesync.toml"), CONFIG).unwrap();
}

#[test]
fn cli_preserves_authored_bytes_and_is_idempotent() {
    for existing in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fixture(root);
        let target = root.join("codemeta.json");
        if existing {
            fs::write(&target, OLD).unwrap();
        }
        let (code, report) = run(root, "write", &["--dry-run"]);
        assert_eq!(code, 1);
        assert_eq!(
            report["edits"][0]["kind"],
            if existing { "replace" } else { "create" }
        );
        assert_eq!(report["authored"][0]["term"], "version");
        assert_eq!(report["authored"][0]["rule"], "version-mismatch");
        assert_eq!(
            report["authored"][0]["message"],
            "version differs from CITATION.cff: expected '1.2.0', found '1.1.0'"
        );
        assert_eq!(report["managed"][0]["rule"], "export-stale");
        if existing {
            assert_eq!(fs::read(&target).unwrap(), OLD);
        } else {
            assert!(!target.exists());
        }
        let (code, applied) = run(root, "write", &[]);
        assert_eq!(code, 1);
        assert_eq!(
            applied["apply"]["applied"],
            serde_json::json!(["codemeta.json"])
        );
        let bytes: Vec<u8> = serde_json::from_value(report["edits"][0]["bytes"].clone()).unwrap();
        assert_eq!(fs::read(target).unwrap(), bytes);
        assert_eq!(fs::read(root.join("CITATION.cff")).unwrap(), CFF);
        assert_eq!(fs::read(root.join("Cargo.toml")).unwrap(), CARGO);
        assert_eq!(fs::read(root.join("citesync.toml")).unwrap(), CONFIG);
        let (code, second) = run(root, "write", &["--dry-run"]);
        assert_eq!(code, 1);
        assert_eq!(second["edits"], serde_json::json!([]));
        assert_eq!(second["authored"], report["authored"]);
    }
}

#[test]
fn cli_rejects_an_identity_alias_even_under_a_different_extension() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fixture(root);
    fs::hard_link(root.join("CITATION.cff"), root.join("codemeta.json")).unwrap();
    let (code, result) = run(root, "write", &[]);
    assert_eq!(code, 3);
    assert!(result["error"].as_str().unwrap().contains("aliases"));
    assert_eq!(fs::read(root.join("codemeta.json")).unwrap(), CFF);
}

#[test]
fn nested_cargo_inherits_from_parent_without_adopting_it() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path();
    let root = workspace.join("members/ripple");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), b"").unwrap();
    let parent = workspace.join("Cargo.toml");
    let ancestor = b"# Kept by hand\n[workspace]\nmembers = ['members/ripple']\nresolver = '3'\n[workspace.package]\nversion = '0.5.0'\nauthors = ['Ada Example']\n";
    let member =
        b"[package]\nname = 'ripple'\nversion.workspace = true\nauthors.workspace = true\n";
    fs::write(&parent, ancestor).unwrap();
    fs::write(root.join("Cargo.toml"), member).unwrap();
    fs::write(
        root.join("citesync.toml"),
        CONFIG
            .strip_prefix(b"source = \"CITATION.cff\"")
            .map(|rest| [b"source = \"Cargo.toml\"".as_slice(), rest].concat())
            .unwrap(),
    )
    .unwrap();

    let (code, report) = run(&root, "write", &[]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(
        report["apply"]["applied"],
        serde_json::json!(["codemeta.json"])
    );
    let actual: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("codemeta.json")).unwrap()).unwrap();
    assert_eq!(actual["version"], "0.5.0");
    assert_eq!(actual["author"][0]["name"], "Ada Example");
    assert_eq!(fs::read(&parent).unwrap(), ancestor);
    assert_eq!(fs::read(root.join("Cargo.toml")).unwrap(), member);
    assert!(!workspace.join("codemeta.json").exists());

    let output = root.join("codemeta.json");
    fs::remove_file(&output).unwrap();
    fs::hard_link(&parent, &output).unwrap();
    let (code, report) = run(&root, "write", &[]);
    assert_eq!(code, 3, "{report}");
    assert!(report["error"].as_str().unwrap().contains("aliases"));
    assert_eq!(fs::read(&output).unwrap(), ancestor);
    assert_eq!(fs::read(&parent).unwrap(), ancestor);
}

#[test]
fn dynamic_pep621_does_not_infer_missing_fields_from_a_peer() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(root.join("Cargo.toml"), CARGO).unwrap();
    fs::write(root.join("CITATION.cff"), CFF).unwrap();
    fs::write(
        root.join("citesync.toml"),
        b"source = 'pyproject.toml'\n[managed]\n'codemeta.json' = 'codemeta-3.0'\n",
    )
    .unwrap();
    let input =
        b"[project]\nname = 'ripple'\ndynamic = ['version']\nauthors = [{name = 'Ada Example'}]\n";
    fs::write(root.join("pyproject.toml"), input).unwrap();
    let (code, report) = run(root, "write", &[]);
    assert!(matches!(code, 0 | 1), "{report}");
    let rendered: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("codemeta.json")).unwrap()).unwrap();
    assert!(rendered.get("version").is_none());
    assert_eq!(rendered["author"][0]["name"], "Ada Example");
    assert_eq!(fs::read(root.join("pyproject.toml")).unwrap(), input);
    let managed = fs::read(root.join("codemeta.json")).unwrap();
    fs::write(
        root.join("pyproject.toml"),
        b"[project]\nname = 'ripple'\ndynamic = ['authors', 'version']\n",
    )
    .unwrap();
    let (code, report) = run(root, "write", &[]);
    assert_eq!(code, 3, "{report}");
    assert_eq!(fs::read(root.join("codemeta.json")).unwrap(), managed);
}

#[test]
fn cli_generation_and_export_use_the_shared_renderers() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("CITATION.cff");
    fs::write(&source, CFF).unwrap();
    let command = |arguments: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
            .args(arguments)
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let bundle = command(&["generate", "--json", "--archive"]);
    let ris = command(&["export", "--json", "--format", "ris"]);
    assert_eq!(bundle["files"]["citation.ris"], ris["text"]);
    assert!(bundle["zip"].as_str().is_some_and(|text| !text.is_empty()));
    assert_eq!(fs::read(source).unwrap(), CFF);
}

#[test]
fn a_virtual_cargo_root_is_a_read_only_workspace_fact_not_a_peer() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let member = root.join("member");
    fs::create_dir(&member).unwrap();
    fs::write(root.join("Cargo.toml"), b"[workspace]\nmembers = ['member']\n[workspace.package]\nversion = '0.5.0'\nauthors = ['Ada Example']\n").unwrap();
    fs::write(
        member.join("Cargo.toml"),
        b"[package]\nname = 'ripple'\nversion.workspace = true\nauthors.workspace = true\n",
    )
    .unwrap();
    fs::write(
        root.join("citesync.toml"),
        b"source = 'member/Cargo.toml'\n[managed]\n'codemeta.json' = 'codemeta-3.0'\n",
    )
    .unwrap();
    let (code, report) = run(root, "write", &[]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["authored"], serde_json::json!([]));
}

#[test]
fn preview_refuses_an_output_whose_directory_does_not_exist() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fixture(root);
    fs::write(
        root.join("citesync.toml"),
        b"source = 'CITATION.cff'\n[managed]\n'refs/software.bib' = 'bibtex'\n",
    )
    .unwrap();
    let (code, report) = run(root, "write", &["--dry-run"]);
    assert_eq!(code, 3, "{report}");
    assert!(report["error"].as_str().unwrap().contains("directory"));
    assert!(!root.join("refs").exists());
}

#[cfg(unix)]
#[test]
fn an_unchanged_unreadable_authored_peer_is_not_a_stale_input() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fixture(root);
    std::os::unix::fs::symlink("missing.json", root.join("package.json")).unwrap();
    let (code, report) = run(root, "write", &[]);
    assert_eq!(code, 1, "{report}");
    assert!(
        report["authored"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| finding["rule"] == "unreadable")
    );
    assert_eq!(
        report["apply"]["applied"],
        serde_json::json!(["codemeta.json"])
    );
    assert!(root.join("package.json").is_symlink());
}

#[test]
fn rejects_managed_citation_that_would_exceed_the_read_limit() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let source = format!(
        "{}\nabstract: '{}'\n",
        String::from_utf8_lossy(CFF),
        "%".repeat(510_000)
    );
    fs::write(root.join("CITATION.cff"), source).unwrap();
    fs::write(
        root.join("citesync.toml"),
        b"source = 'CITATION.cff'\n[managed]\n'citation.bib' = 'bibtex'\n",
    )
    .unwrap();
    let target = root.join("citation.bib");
    fs::write(&target, b"previous citation").unwrap();
    for extra in [&["--dry-run"][..], &[]] {
        let (code, report) = run(root, "write", extra);
        assert_eq!(code, 3, "{report}");
        assert!(
            report["error"]
                .as_str()
                .unwrap()
                .contains("exceeds 1000000 bytes"),
            "{report}"
        );
        assert_eq!(fs::read(&target).unwrap(), b"previous citation");
    }
}

#[cfg(unix)]
#[test]
fn root_through_a_symlinked_directory_resolves_like_cd() {
    let directory = tempfile::tempdir().unwrap();
    let real = directory.path().join("real");
    fs::create_dir(&real).unwrap();
    fixture(&real);
    let link = directory.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    for root in [link.clone(), link.join("..").join("link")] {
        let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
            .args(["check", "--json", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(1),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
    // Only the root is resolved: a managed output that links outside it is still refused.
    let outside = directory.path().join("outside.json");
    fs::write(&outside, b"untouched").unwrap();
    std::os::unix::fs::symlink(&outside, real.join("codemeta.json")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
        .args(["write", "--json", "--root"])
        .arg(&link)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stdout).contains("symlink"));
    assert_eq!(fs::read(&outside).unwrap(), b"untouched");
    assert!(real.join("codemeta.json").is_symlink());
}

#[test]
fn a_missing_root_is_named_in_the_error() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing");
    let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
        .args(["check", "--root"])
        .arg(&missing)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--root") && stderr.contains("missing"),
        "{stderr}"
    );
}

#[test]
fn a_crlf_checkout_of_a_current_managed_output_is_not_stale() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fixture(root);
    fs::write(
        root.join("citesync.toml"),
        b"source = 'CITATION.cff'\n[managed]\n'codemeta.json' = 'codemeta-3.0'\n'CITATION.bib' = 'bibtex'\n",
    )
    .unwrap();
    // Leave Cargo.toml out: its version differs, and this test is about managed outputs only.
    fs::remove_file(root.join("Cargo.toml")).unwrap();
    let (code, report) = run(root, "write", &[]);
    assert_eq!(code, 0, "{report}");
    for path in ["codemeta.json", "CITATION.bib"] {
        let lf = fs::read(root.join(path)).unwrap();
        let crlf = String::from_utf8(lf).unwrap().replace('\n', "\r\n");
        fs::write(root.join(path), crlf).unwrap();
    }
    let (code, report) = run(root, "check", &[]);
    assert_eq!(code, 0, "{report}");
    let (code, report) = run(root, "write", &["--dry-run"]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["edits"], serde_json::json!([]));
}

#[test]
fn a_stale_crlf_managed_output_diffs_and_writes_in_crlf() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fixture(root);
    fs::write(
        root.join("citesync.toml"),
        b"source = 'CITATION.cff'\n[managed]\n'codemeta.json' = 'codemeta-3.0'\n",
    )
    .unwrap();
    fs::remove_file(root.join("Cargo.toml")).unwrap();
    assert_eq!(run(root, "write", &[]).0, 0);
    let target = root.join("codemeta.json");
    let lf = String::from_utf8(fs::read(&target).unwrap()).unwrap();
    fs::write(&target, lf.replace('\n', "\r\n")).unwrap();
    let cff = String::from_utf8(CFF.to_vec()).unwrap();
    fs::write(
        root.join("CITATION.cff"),
        cff.replace("\nversion: 1.2.0", "\nversion: 1.3.0"),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
        .args(["write", "--dry-run", "--root"])
        .arg(fs::canonicalize(root).unwrap())
        .output()
        .unwrap();
    let diff = String::from_utf8_lossy(&output.stdout);
    let changed = diff
        .lines()
        .filter(|line| {
            line.starts_with(['-', '+']) && !line.starts_with("---") && !line.starts_with("+++")
        })
        .count();
    assert_eq!(changed, 2, "{diff}");
    assert_eq!(run(root, "write", &[]).0, 0);
    let written = String::from_utf8(fs::read(&target).unwrap()).unwrap();
    assert!(written.contains("1.3.0"), "{written}");
    assert_eq!(
        written.matches('\n').count(),
        written.matches("\r\n").count()
    );
    assert_eq!(run(root, "check", &[]).0, 0);
}

#[test]
fn export_and_generate_read_inherited_cargo_fields_as_check_does() {
    let directory = tempfile::tempdir().unwrap();
    let member = directory.path().join("member");
    fs::create_dir(&member).unwrap();
    fs::write(
        directory.path().join("Cargo.toml"),
        b"[workspace]\nmembers = ['member']\n[workspace.package]\nversion = '0.5.0'\nauthors = ['Ada Example']\n",
    )
    .unwrap();
    let manifest = member.join("Cargo.toml");
    fs::write(
        &manifest,
        b"[package]\nname = 'ripple'\nversion.workspace = true\nauthors.workspace = true\n",
    )
    .unwrap();
    for arguments in [
        &["export", "--json", "--format", "cff"][..],
        &["generate", "--json"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
            .args(arguments)
            .arg(&manifest)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{arguments:?}: {stderr}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("0.5.0"), "{arguments:?}: {stdout}");
    }
}

#[test]
fn settings_left_in_an_old_config_place_are_an_error() {
    for (path, contents) in [
        (".citesync.toml", "source = 'CITATION.cff'\n"),
        (
            "pyproject.toml",
            "[project]\nname = 'ripple'\n[tool.citesync]\nsource = 'CITATION.cff'\n",
        ),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::write(root.join("CITATION.cff"), CFF).unwrap();
        fs::write(root.join(path), contents).unwrap();
        let (code, report) = run(root, "check", &[]);
        assert_eq!(code, 3, "{path}: {report}");
        let error = report["error"].as_str().unwrap();
        assert!(
            error.contains("move its settings to citesync.toml"),
            "{error}"
        );
        // citesync.toml beside them does not make the old settings safe to ignore.
        fs::write(root.join("citesync.toml"), CONFIG).unwrap();
        let (code, report) = run(root, "check", &[]);
        assert_eq!(code, 3, "{path}: {report}");
        assert!(report["error"].as_str().unwrap().contains(path), "{report}");
    }
}

#[cfg(unix)]
#[test]
fn a_parent_the_user_may_only_traverse_does_not_stop_a_run() {
    use std::os::unix::fs::PermissionsExt as _;
    let directory = tempfile::tempdir().unwrap();
    let parent = directory.path().join("home");
    let root = parent.join("project");
    fs::create_dir_all(&root).unwrap();
    fixture(&root);
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o311)).unwrap();
    let results = ["check", "write"].map(|command| run(&root, command, &[]));
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).unwrap();
    for (code, report) in results {
        // The fixture's Cargo.toml has another version, so both runs end with a finding.
        assert_eq!(code, 1, "{report}");
    }
    assert!(root.join("codemeta.json").is_file());
}

#[test]
fn a_directory_counts_as_missing_only_where_no_setting_names_it() {
    const NPM: &str = r#"{"name":"ripple","version":"1.2.0"}"#;
    for (directory_name, config, args, expected) in [
        ("METADATA", None, &[] as &[&str], Ok("package.json")),
        ("CITATION.cff", None, &[], Ok("package.json")),
        ("METADATA", None, &["--source", "METADATA"], Err("METADATA")),
        (
            "METADATA",
            Some("source = 'METADATA'\n"),
            &[],
            Err("METADATA"),
        ),
        (
            "codemeta.json",
            Some("[managed]\n'codemeta.json' = 'codemeta-3.0'\n"),
            &[],
            Err("codemeta.json"),
        ),
        ("citesync.toml", None, &[], Err("citesync.toml")),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir(root.join(directory_name)).unwrap();
        fs::write(root.join("package.json"), NPM).unwrap();
        if let Some(config) = config {
            fs::write(root.join("citesync.toml"), config).unwrap();
        }
        let (code, report) = run(root, "check", args);
        match expected {
            Ok(source) => {
                assert_eq!(code, 0, "{directory_name}: {report}");
                assert_eq!(report["source"], source);
            }
            Err(path) => {
                assert_eq!(code, 3, "{directory_name}: {report}");
                let error = report["error"].as_str().unwrap();
                assert!(
                    error.contains(path) && error.contains("unexpected file type"),
                    "{error}"
                );
            }
        }
    }
}

#[test]
fn a_lowercase_citation_cff_is_not_skipped_without_a_word() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(root.join("citation.cff"), CFF).unwrap();
    fs::write(root.join("package.json"), r#"{"version":"2.0.0"}"#).unwrap();
    if root.join("CITATION.cff").exists() {
        // Names ignore case here, so the file is read as CITATION.cff.
        assert_eq!(run(root, "check", &[]).0, 1);
        return;
    }
    let (code, report) = run(root, "check", &[]);
    assert_eq!(code, 3, "{report}");
    assert!(
        report["error"]
            .as_str()
            .unwrap()
            .contains("rename it to CITATION.cff"),
        "{report}"
    );
    let (code, report) = run(root, "check", &["--source", "citation.cff"]);
    assert_eq!((code, &report["source"]), (1, &"citation.cff".into()));
    // A project may hold both names; the documented one is read.
    fs::write(root.join("CITATION.cff"), CFF).unwrap();
    let (code, report) = run(root, "check", &[]);
    assert_eq!((code, &report["source"]), (1, &"CITATION.cff".into()));
}

#[cfg(unix)]
#[test]
fn a_write_into_a_read_only_directory_names_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let directory = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(directory.path()).unwrap();
    fixture(&root);
    fs::set_permissions(&root, fs::Permissions::from_mode(0o555)).unwrap();
    let writable = fs::write(root.join("probe"), b"").is_ok();
    let (code, report) = run(&root, "write", &[]);
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    if writable {
        return; // Root ignores the mode.
    }
    assert_eq!(code, 3, "{report}");
    let error = report["apply"]["error"].as_str().unwrap();
    let expected = format!(
        "cannot create a temporary directory in {}: ",
        root.display()
    );
    assert!(error.contains(&expected), "{error}");
}
