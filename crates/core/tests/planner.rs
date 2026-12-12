use citesync_core::{Input, Options, Snapshot, plan};

const CFF: &[u8] = include_bytes!("fixtures/CITATION.cff");
const CARGO: &[u8] = include_bytes!("fixtures/Cargo.toml");
const CONFIG: &[u8] = include_bytes!("fixtures/citesync.toml");
const OLD: &[u8] = include_bytes!("fixtures/codemeta.json");

#[test]
fn regenerates_only_adopted_output() -> Result<(), String> {
    let mut rendered = Vec::new();
    for existing in [Input::Missing, Input::Present(OLD.to_vec())] {
        let mut snapshot = Snapshot::from([
            ("citesync.toml".into(), Input::Present(CONFIG.to_vec())),
            ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
            ("Cargo.toml".into(), Input::Present(CARGO.to_vec())),
            ("codemeta.json".into(), existing),
        ]);
        let outcome = plan(
            &snapshot,
            Options {
                write: true,
                ..Options::default()
            },
            &Default::default(),
        )?;
        assert_eq!(outcome.edits.len(), 1);
        assert_eq!(outcome.edits[0].path, "codemeta.json");
        assert_eq!(outcome.authored.len(), 2);
        let bytes = outcome.edits[0].bytes.clone();
        let data: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        assert_eq!(
            data["author"][0]["@id"],
            "https://orcid.org/0000-0002-1825-0097"
        );
        assert_eq!(data["author"][1]["familyName"], "Sample");
        snapshot.insert("codemeta.json".into(), Input::Present(bytes.clone()));
        let second = plan(
            &snapshot,
            Options {
                write: true,
                ..Options::default()
            },
            &Default::default(),
        )?;
        assert!(second.edits.is_empty());
        assert_eq!(second.authored, outcome.authored);
        assert_eq!(snapshot["CITATION.cff"], Input::Present(CFF.to_vec()));
        assert_eq!(snapshot["Cargo.toml"], Input::Present(CARGO.to_vec()));
        rendered.push(bytes);
    }
    assert_eq!(rendered[0], rendered[1]);
    Ok(())
}

#[test]
fn legacy_paths_and_aliases_do_not_grant_ownership() {
    for config in [
        "source = 'CITATION.cff'\nfiles = ['codemeta.json']",
        "source = 'CITATION.cff'\nexports = ['codemeta.json']",
        "source = 'CITATION.cff'\nwrite-manifests = true",
        "source = 'CITATION.cff'\n[managed]\n'../a.json' = 'codemeta-3.0'",
        "source = 'CITATION.cff'\n[managed]\n'/a.json' = 'codemeta-3.0'",
        "source = 'CITATION.cff'\n[managed]\n'output/*.json' = 'codemeta-3.0'",
        "source = 'CITATION.cff'\n[managed]\n'citation.cff' = 'codemeta-3.0'",
        "source = 'CITATION.cff'\n[managed]\n'Cargo.toml' = 'codemeta-3.0'",
        "source = 'CITATION.cff'\n[managed]\n'CITESYNC.toml' = 'codemeta-3.0'",
        "source = 'CITATION.cff'\n[managed]\n'a.json' = 'codemeta-3.0'\n'A.json' = 'codemeta-3.0'",
    ] {
        let snapshot = Snapshot::from([
            (
                "citesync.toml".into(),
                Input::Present(config.as_bytes().into()),
            ),
            ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
        ]);
        assert!(
            plan(
                &snapshot,
                Options {
                    write: true,
                    ..Options::default()
                },
                &Default::default()
            )
            .is_err(),
            "{config}"
        );
    }
}

#[test]
fn existing_codemeta_four_requires_explicit_adoption_or_migration() -> Result<(), String> {
    let v4 = br#"{"@context":"https://w3id.org/codemeta/4.0","@type":"SoftwareSourceCode","name":"Earlier name"}"#;
    let mut snapshot = Snapshot::from([
        ("citesync.toml".into(), Input::Present(CONFIG.to_vec())),
        ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
        ("codemeta.json".into(), Input::Present(v4.to_vec())),
    ]);
    let opts = Options {
        write: true,
        ..Options::default()
    };
    assert!(
        matches!(plan(&snapshot, opts, &Default::default()), Err(error) if error.contains("explicitly migrate"))
    );
    let migrated = plan(
        &snapshot,
        Options {
            migrate_codemeta: true,
            ..opts
        },
        &Default::default(),
    )?;
    let doc: serde_json::Value =
        serde_json::from_slice(&migrated.edits[0].bytes).map_err(|e| e.to_string())?;
    assert_eq!(doc["@context"], "https://w3id.org/codemeta/3.0");
    let adopted = String::from_utf8_lossy(CONFIG).replace("codemeta-3.0", "codemeta-4.0");
    snapshot.insert("citesync.toml".into(), Input::Present(adopted.into_bytes()));
    let updated = plan(&snapshot, opts, &Default::default())?;
    let doc: serde_json::Value =
        serde_json::from_slice(&updated.edits[0].bytes).map_err(|e| e.to_string())?;
    assert_eq!(doc["@context"], "https://w3id.org/codemeta/4.0");
    snapshot.insert(
        "codemeta.json".into(),
        Input::Present(updated.edits[0].bytes.clone()),
    );
    assert!(plan(&snapshot, opts, &Default::default())?.edits.is_empty());
    Ok(())
}

#[test]
fn every_codemeta_four_context_requires_versioned_adoption() {
    for context in [
        serde_json::json!("http://w3id.org/codemeta/4.0"),
        serde_json::json!("https://w3id.org/codemeta/v4.0"),
        serde_json::json!(["https://w3id.org/codemeta/4.0/", {"schema": "https://schema.org/"}]),
    ] {
        for renderer in ["codemeta-3.0", "bibtex"] {
            let config =
                format!("source = 'CITATION.cff'\n[managed]\n'adopted.json' = '{renderer}'");
            let current = serde_json::to_vec(
                &serde_json::json!({"@context": context, "name": "Earlier title"}),
            )
            .unwrap();
            let snapshot = Snapshot::from([
                ("citesync.toml".into(), Input::Present(config.into_bytes())),
                ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
                ("adopted.json".into(), Input::Present(current)),
            ]);
            assert!(
                matches!(plan(&snapshot, Options { write: true, ..Options::default() }, &Default::default()), Err(reason) if reason.contains("explicitly migrate")),
                "{context}: {renderer}"
            );
        }
    }
}

#[test]
fn unsupported_manifest_names_still_cannot_be_adopted() {
    for path in [
        "typst.toml",
        "_extension.yml",
        "_extension.yaml",
        "composer.json",
        "ro-crate-metadata.json",
        "croissant.json",
    ] {
        let config = format!("source = 'CITATION.cff'\n[managed]\n'{path}' = 'codemeta-3.0'");
        let snapshot = Snapshot::from([
            ("citesync.toml".into(), Input::Present(config.into_bytes())),
            ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
            (
                path.into(),
                Input::Present(b"# maintained elsewhere\n".to_vec()),
            ),
        ]);
        assert!(
            plan(
                &snapshot,
                Options {
                    write: true,
                    ..Options::default()
                },
                &Default::default()
            )
            .is_err(),
            "{path}"
        );
    }
}

#[test]
fn zenodo_does_not_render_a_license_expression_as_a_single_id() {
    let source = [CFF, b"license: [MIT, Apache-2.0]\n"].concat();
    let config = b"source = 'CITATION.cff'\n[managed]\n'.zenodo.json' = 'zenodo'\n";
    let snapshot = Snapshot::from([
        ("citesync.toml".into(), Input::Present(config.to_vec())),
        ("CITATION.cff".into(), Input::Present(source)),
    ]);
    assert!(
        matches!(plan(&snapshot, Options { write: true, ..Options::default() }, &Default::default()), Err(reason) if reason.contains("one licence"))
    );
}

#[test]
fn manifest_names_and_singular_author_slots_use_comparable_fields() -> Result<(), String> {
    let npm = br#"{"name":"ripple-counter","version":"1.2.0","author":"Ada Example"}"#;
    let snapshot = Snapshot::from([
        ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
        ("package.json".into(), Input::Present(npm.to_vec())),
    ]);
    for source in ["CITATION.cff", "package.json"] {
        let result = plan(
            &snapshot,
            Options {
                source: Some(source),
                ..Options::default()
            },
            &Default::default(),
        )?;
        assert!(result.authored.is_empty(), "{:?}", result.authored);
    }
    Ok(())
}

#[test]
fn a_peer_without_people_does_not_mismatch_them() -> Result<(), String> {
    for (path, peer) in [
        (
            "codemeta.json",
            &br#"{"@context": "https://w3id.org/codemeta/3.0", "name": "Ripple counter", "version": "1.2.0"}"#[..],
        ),
        (".zenodo.json", br#"{"title": "Ripple counter", "version": "1.2.0"}"#),
        ("package.json", br#"{"name": "ripple-counter", "version": "1.2.0"}"#),
        (
            "pyproject.toml",
            b"[project]\nname = 'ripple-counter'\nversion = '1.2.0'\n[build-system]\nrequires = []\n",
        ),
        ("Cargo.toml", b"[package]\nname = 'ripple-counter'\nversion = '1.2.0'\n"),
        ("PKG-INFO", b"Metadata-Version: 2.4\nName: ripple-counter\nVersion: 1.2.0\n"),
    ] {
        let snapshot = Snapshot::from([
            ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
            (path.into(), Input::Present(peer.to_vec())),
        ]);
        let result = plan(
            &snapshot,
            Options {
                source: Some("CITATION.cff"),
                ..Options::default()
            }, &Default::default())?;
        assert!(result.authored.is_empty(), "{path}: {:?}", result.authored);
    }
    Ok(())
}

#[test]
fn unreleased_manifests_are_compared_only_as_an_explicit_source() -> Result<(), String> {
    // Each differs from CITATION.cff in its version, so a comparison would report it.
    for (path, manifest) in [
        (
            "package.json",
            &br#"{"name": "ripple-counter", "version": "9.0.0", "private": true}"#[..],
        ),
        (
            "pyproject.toml",
            b"[project]\nname = 'ripple-counter'\nversion = '9.0.0'\n",
        ),
        ("pyproject.toml", b"[tool.ruff]\nline-length = 100\n"),
        (
            "Cargo.toml",
            b"[workspace]\nmembers = []\n[workspace.package]\nversion = '9.0.0'\n",
        ),
    ] {
        let snapshot = Snapshot::from([
            ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
            (path.into(), Input::Present(manifest.to_vec())),
        ]);
        let result = plan(&snapshot, Options::default(), &Default::default())?;
        assert_eq!(result.source, "CITATION.cff", "{path}");
        assert!(result.authored.is_empty(), "{path}: {:?}", result.authored);
    }
    for (path, manifest) in [
        ("package.json", &br#"{"name": "ripple-counter", "version": "9.0.0", "private": false}"#[..]),
        (
            "pyproject.toml",
            b"[project]\nname = 'ripple-counter'\nversion = '9.0.0'\n[build-system]\nrequires = []\n",
        ),
        ("Cargo.toml", b"[package]\nname = 'ripple-counter'\nversion = '9.0.0'\n[workspace]\n"),
    ] {
        let snapshot = Snapshot::from([
            ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
            (path.into(), Input::Present(manifest.to_vec())),
        ]);
        let options = Options {
            source: Some("CITATION.cff"),
            ..Options::default()
        };
        let released = plan(&snapshot, options, &Default::default())?;
        assert_eq!(released.authored.len(), 1, "{path}: {:?}", released.authored);
    }
    let private = br#"{"name": "ripple-counter", "version": "9.0.0", "private": true}"#;
    let alone = Snapshot::from([("package.json".into(), Input::Present(private.to_vec()))]);
    assert!(
        matches!(plan(&alone, Options::default(), &Default::default()), Err(reason) if reason.starts_with("no eligible authority")),
    );
    let snapshot = Snapshot::from([
        ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
        ("package.json".into(), Input::Present(private.to_vec())),
    ]);
    let explicit = plan(
        &snapshot,
        Options {
            source: Some("package.json"),
            ..Options::default()
        },
        &Default::default(),
    )?;
    assert_eq!(explicit.authored[0].term.as_deref(), Some("version"));
    Ok(())
}

#[test]
fn toml_errors_are_one_line() {
    let cff = ("CITATION.cff".into(), Input::Present(CFF.to_vec()));
    let mut messages = Vec::new();
    for config in [&b"source = \n"[..], b"source = 3\n", b"ignore = []\n"] {
        let snapshot = Snapshot::from([
            cff.clone(),
            ("citesync.toml".into(), Input::Present(config.to_vec())),
        ]);
        messages.push(
            plan(&snapshot, Options::default(), &Default::default())
                .err()
                .unwrap_or_default(),
        );
    }
    let broken = b"[project\n[build-system]\n";
    let snapshot = Snapshot::from([
        cff,
        ("pyproject.toml".into(), Input::Present(broken.to_vec())),
    ]);
    match plan(
        &snapshot,
        Options {
            source: Some("CITATION.cff"),
            ..Options::default()
        },
        &Default::default(),
    ) {
        Ok(result) => messages.extend(result.authored.into_iter().map(|finding| finding.message)),
        Err(error) => messages.push(error),
    }
    let lint = citesync_core::validate(
        [("pyproject.toml", Some("pyproject.toml"), broken)],
        citesync_core::ReportFormat::Json,
        "0.11.0-alpha.1",
    );
    messages.push(
        lint["findings"][0]["message"]
            .as_str()
            .unwrap_or_default()
            .into(),
    );
    assert_eq!(messages.len(), 5, "{messages:?}");
    for message in messages {
        assert!(
            message.contains("citesync.toml: ") || message.starts_with("line 1, column"),
            "{message:?}"
        );
        assert!(
            !message.is_empty() && !message.contains('\n'),
            "{message:?}"
        );
    }
}

#[test]
fn project_paths_refuse_reserved_and_non_portable_parts() {
    for path in [
        "",
        "a//b.json",
        "/a.json",
        "../a.json",
        "a./b.json",
        "a /b.json",
        " a.json",
        "a\\b.json",
        "a:b.json",
        "out/*.json",
        "a\u{7}.json",
        "CON",
        "nul.json",
        "COM1.json",
        "lpt9",
        "com².txt",
        ".git/config",
        "sub/.GIT",
    ] {
        assert!(citesync_core::project_path(path).is_err(), "{path:?}");
    }
    for path in [
        "CITATION.cff",
        "docs/refs.bib",
        "COM.json",
        "COM10.json",
        ".github/x",
    ] {
        assert_eq!(citesync_core::project_path(path), Ok(()), "{path:?}");
    }
}

/// Every name Git itself refuses as an alias of `.git` (`is_ntfs_dotgit`, `is_hfs_dotgit`).
#[test]
fn project_paths_refuse_every_git_dir_alias() {
    for path in [
        ".git",
        ".GIT",
        "sub/.Git/x",
        ".git.",
        ".git ",
        ".git. .",
        ".git::$INDEX_ALLOCATION/x",
        "git~1",
        "GIT~1/hooks/post-checkout",
        "Git~2/config",
        "git~10",
        "git~1.",
        "git~1::$INDEX_ALLOCATION",
        ".g\u{200c}it/hooks/x",
        "\u{feff}.git",
        ".gi\u{206f}T/config",
    ] {
        assert!(citesync_core::project_path(path).is_err(), "{path:?}");
    }
    for path in [
        ".gitignore",
        ".github/x",
        "git",
        "git~",
        "git~a",
        "gitx~1",
        "a.git",
    ] {
        assert_eq!(citesync_core::project_path(path), Ok(()), "{path:?}");
    }
}

#[test]
fn authority_input_at_the_byte_limit_is_read_and_one_byte_over_is_refused() {
    let limit = citesync_core::MAX_BYTES;
    for (size, accepted) in [(limit, true), (limit + 1, false)] {
        let mut source = CFF.to_vec();
        source.push(b'#');
        source.resize(size - 1, b'x');
        source.push(b'\n');
        let snapshot = Snapshot::from([("CITATION.cff".into(), Input::Present(source))]);
        let result = plan(&snapshot, Options::default(), &Default::default());
        assert_eq!(result.is_ok(), accepted, "{size}: {:?}", result.err());
    }
}

#[test]
fn a_cargo_workspace_manifest_cannot_be_a_managed_output() {
    let snapshot = Snapshot::from([
        (
            "citesync.toml".into(),
            Input::Present(
                b"source = 'CITATION.cff'\n[managed]\n'shared.toml' = 'codemeta-3.0'\n".to_vec(),
            ),
        ),
        ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
        (
            "shared.toml".into(),
            Input::Present(b"[workspace]\n[workspace.package]\nversion = '1.2.0'\n".to_vec()),
        ),
    ]);
    let result = plan(
        &snapshot,
        Options {
            write: true,
            cargo_workspace: Some("shared.toml"),
            ..Options::default()
        },
        &Default::default(),
    );
    assert!(
        matches!(&result, Err(reason) if reason.contains("overlaps")),
        "{:?}",
        result.map(|plan| plan.edits)
    );
}

#[test]
fn inferred_authority_skips_outputs_workspaces_and_missing_inputs() -> Result<(), String> {
    let manifest = b"[package]\nname = 'ripple'\nversion = '9.9.9'\n[workspace]\n".to_vec();
    let mut snapshot = Snapshot::from([
        (
            "citesync.toml".into(),
            Input::Present(b"[managed]\n'codemeta.json' = 'codemeta-3.0'\n".to_vec()),
        ),
        ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
        ("codemeta.json".into(), Input::Present(OLD.to_vec())),
        ("Cargo.toml".into(), Input::Present(manifest)),
        (
            "tools/Cargo.toml".into(),
            Input::Present(b"[workspace]\nmembers = []\n".to_vec()),
        ),
        ("package.json".into(), Input::Missing),
    ]);
    let options = Options {
        cargo_workspace: Some("Cargo.toml"),
        ..Options::default()
    };
    let result = plan(&snapshot, options, &Default::default())?;
    assert_eq!(result.source, "CITATION.cff");
    // The workspace manifest is a read-only fact, so its own version is not compared.
    assert_eq!(result.authored, Vec::new());
    assert_eq!(result.edits.len(), 1);

    snapshot.remove("CITATION.cff");
    assert_eq!(
        plan(&snapshot, options, &Default::default())
            .err()
            .as_deref(),
        Some("no eligible authority found, select one with --source or `source` in citesync.toml")
    );
    Ok(())
}

#[test]
fn an_explicit_workspace_reaches_the_authority_and_a_root_cargo_peer() -> Result<(), String> {
    let member = b"[package]\nname = 'ripple'\nversion.workspace = true\n".to_vec();
    let workspace = b"[workspace]\n[workspace.package]\nversion = '1.2.0'\n".to_vec();
    for (source, peer, shared) in [
        ("member/Cargo.toml", "CITATION.cff", "Cargo.toml"),
        ("CITATION.cff", "Cargo.toml", "shared.toml"),
    ] {
        let snapshot = Snapshot::from([
            ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
            (
                if source == "CITATION.cff" {
                    peer
                } else {
                    source
                }
                .into(),
                Input::Present(member.clone()),
            ),
            (shared.into(), Input::Present(workspace.clone())),
        ]);
        let result = plan(
            &snapshot,
            Options {
                source: Some(source),
                cargo_workspace: Some(shared),
                ..Options::default()
            },
            &Default::default(),
        )?;
        assert!(
            result
                .authored
                .iter()
                .all(|finding| finding.rule.id() != "unreadable"
                    && finding.term.as_deref() != Some("version")),
            "{source}: {:?}",
            result.authored
        );
    }
    Ok(())
}

fn mismatches(files: &[(&str, &[u8])]) -> Result<Vec<String>, String> {
    let snapshot: Snapshot = files
        .iter()
        .map(|(path, bytes)| ((*path).into(), Input::Present(bytes.to_vec())))
        .collect();
    let result = plan(
        &snapshot,
        Options {
            source: Some(files[0].0),
            ..Options::default()
        },
        &Default::default(),
    )?;
    Ok(result
        .authored
        .into_iter()
        .map(|finding| finding.term.unwrap_or(finding.rule.id().into()))
        .collect())
}

fn codemeta(fields: &str) -> Vec<u8> {
    format!(r#"{{"@context":"https://w3id.org/codemeta/3.0","name":"Ripple counter",{fields}}}"#)
        .into_bytes()
}

#[test]
fn authors_compare_in_order_with_both_name_parts() -> Result<(), String> {
    let person = |given: &str, family: &str| {
        format!(r#"{{"@type":"Person","givenName":"{given}","familyName":"{family}"}}"#)
    };
    let ada = r#"{"@type":"Person","@id":"https://orcid.org/0000-0002-1825-0097","givenName":"Ada","familyName":"Example"}"#;
    for (authors, expected) in [
        (format!("{ada},{}", person("Robin", "Sample")), vec![]),
        (
            format!("{ada},{}", person("Robin", "Other")),
            vec!["author"],
        ),
        (
            format!("{},{ada}", person("Robin", "Sample")),
            vec!["author"],
        ),
        (
            format!("{},{}", person("Ada", "Sample"), person("Robin", "Sample")),
            vec!["author"],
        ),
    ] {
        let peer = codemeta(&format!(r#""author":[{authors}]"#));
        assert_eq!(
            mismatches(&[("CITATION.cff", CFF), ("codemeta.json", &peer)])?,
            expected,
            "{authors}"
        );
    }
    Ok(())
}

#[test]
fn explicit_person_kinds_must_agree() -> Result<(), String> {
    let source = codemeta(r#""author":[{"@type":"Person","name":"Ada Example"}]"#);
    for (kind, expected) in [("Person", vec![]), ("Organization", vec!["author"])] {
        let peer = codemeta(&format!(
            r#""author":[{{"@type":"{kind}","name":"Ada Example"}}]"#
        ));
        assert_eq!(
            mismatches(&[("codemeta.json", &source), ("dataset.codemeta.json", &peer)])?,
            expected,
            "{kind}"
        );
    }
    Ok(())
}

#[test]
fn equivalent_versions_keyword_sets_and_qualified_swhids_agree() -> Result<(), String> {
    let hash = "0123456789abcdef0123456789abcdef01234567";
    let source = [
        CFF,
        format!(
            "keywords: [lens, ripple]\nidentifiers:\n  - type: swh\n    value: 'swh:1:dir:{hash};origin=https://example.org/ripple'\n"
        )
        .as_bytes(),
    ]
    .concat();
    for (fields, expected) in [
        (
            format!(r#""version":"1.2","keywords":"ripple, lens","identifier":"swh:1:dir:{hash}""#),
            vec![],
        ),
        (r#""version":"1.3""#.into(), vec!["version"]),
        (r#""keywords":["ripple","optics"]"#.into(), vec!["keywords"]),
        (
            format!(r#""identifier":"swh:1:dir:{}""#, "f".repeat(40)),
            vec!["swhid"],
        ),
    ] {
        let peer = codemeta(&fields);
        assert_eq!(
            mismatches(&[("CITATION.cff", &source), ("codemeta.json", &peer)])?,
            expected,
            "{fields}"
        );
    }
    Ok(())
}

#[test]
fn manifest_authors_skip_only_entries_their_format_allows() -> Result<(), String> {
    for (path, peer, expected) in [
        (
            "package.json",
            &br#"{"name":"ripple","author":null}"#[..],
            vec![],
        ),
        (
            "package.json",
            br#"{"name":"ripple","author":"Robin Sample"}"#,
            vec!["author"],
        ),
        (
            "pyproject.toml",
            b"[project]\nname = 'ripple'\nauthors = [{email = 'ada@example.org'}, {name = 'Ada Example'}, {name = 'Robin Sample'}]\n",
            vec![],
        ),
    ] {
        assert_eq!(
            mismatches(&[("CITATION.cff", CFF), (path, peer)])?,
            expected,
            "{}",
            String::from_utf8_lossy(peer)
        );
    }
    Ok(())
}

#[test]
fn citation_cff_is_the_default_source_among_several() -> Result<(), String> {
    let pyproject = b"[build-system]\nrequires = []\n\n[project]\nname = \"ripple-counter\"\nversion = \"1.2.0\"\n";
    let package = br#"{"name": "ripple-counter", "version": "1.2.0"}"#;
    let snapshot = Snapshot::from([
        ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
        ("pyproject.toml".into(), Input::Present(pyproject.to_vec())),
        ("package.json".into(), Input::Present(package.to_vec())),
    ]);
    assert_eq!(
        plan(&snapshot, Options::default(), &Default::default())?.source,
        "CITATION.cff"
    );
    let without = Snapshot::from([
        ("pyproject.toml".into(), Input::Present(pyproject.to_vec())),
        ("package.json".into(), Input::Present(package.to_vec())),
    ]);
    assert_eq!(
        plan(&without, Options::default(), &Default::default())
            .err()
            .as_deref(),
        Some(
            "multiple eligible authorities (package.json, pyproject.toml), select one with --source or `source` in citesync.toml"
        )
    );
    Ok(())
}
