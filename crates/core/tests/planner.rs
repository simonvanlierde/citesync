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
