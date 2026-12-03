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
