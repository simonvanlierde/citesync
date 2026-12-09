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
                }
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
    assert!(matches!(plan(&snapshot, opts), Err(error) if error.contains("explicitly migrate")));
    let migrated = plan(
        &snapshot,
        Options {
            migrate_codemeta: true,
            ..opts
        },
    )?;
    let doc: serde_json::Value =
        serde_json::from_slice(&migrated.edits[0].bytes).map_err(|e| e.to_string())?;
    assert_eq!(doc["@context"], "https://w3id.org/codemeta/3.0");
    let adopted = String::from_utf8_lossy(CONFIG).replace("codemeta-3.0", "codemeta-4.0");
    snapshot.insert("citesync.toml".into(), Input::Present(adopted.into_bytes()));
    let updated = plan(&snapshot, opts)?;
    let doc: serde_json::Value =
        serde_json::from_slice(&updated.edits[0].bytes).map_err(|e| e.to_string())?;
    assert_eq!(doc["@context"], "https://w3id.org/codemeta/4.0");
    snapshot.insert(
        "codemeta.json".into(),
        Input::Present(updated.edits[0].bytes.clone()),
    );
    assert!(plan(&snapshot, opts)?.edits.is_empty());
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
                matches!(plan(&snapshot, Options { write: true, ..Options::default() }), Err(reason) if reason.contains("explicitly migrate")),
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
                }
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
        matches!(plan(&snapshot, Options { write: true, ..Options::default() }), Err(reason) if reason.contains("one licence"))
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
            },
        )?;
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
        let result = plan(&snapshot, Options::default())?;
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
        let released = plan(&snapshot, options)?;
        assert_eq!(released.authored.len(), 1, "{path}: {:?}", released.authored);
    }
    let private = br#"{"name": "ripple-counter", "version": "9.0.0", "private": true}"#;
    let alone = Snapshot::from([("package.json".into(), Input::Present(private.to_vec()))]);
    assert!(
        matches!(plan(&alone, Options::default()), Err(reason) if reason.starts_with("no eligible authority")),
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
            plan(&snapshot, Options::default())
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
    ) {
        Ok(result) => messages.extend(result.authored.into_iter().map(|finding| finding.message)),
        Err(error) => messages.push(error),
    }
    let lint = citesync_core::hosted_lint_report(
        "pyproject.toml",
        Some("pyproject.toml"),
        broken,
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
