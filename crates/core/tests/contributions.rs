//! People and CRediT roles across formats: ORCID matching, `id`/`type` aliases,
//! dangling roles and Zenodo contributors.
//!
//! The v0.10.0 Python CLI merged a corrected name into the matched person and kept
//! fields such as an affiliation. The Rust planner regenerates a managed file from the
//! authority instead (docs/write.md: a managed file loses anything the renderer cannot
//! derive), so these tests assert that.

use citesync_core::{Input, Options, Snapshot, export, plan};
use serde_json::{Value, json};

const ORCID: &str = "https://orcid.org/0000-0002-1825-0097";

/// A CodeMeta authority in CRediT Matrix's shape: people plus `Role` entries that
/// point at a person's ORCID.
fn authority() -> Value {
    json!({
        "@context": "https://w3id.org/codemeta/3.0",
        "@type": "SoftwareSourceCode",
        "name": "Example microscopy tools",
        "version": "1.0.0",
        "author": [
            {"@type": "Person", "@id": ORCID, "givenName": "Marie", "familyName": "Skłodowska-Curie"},
            {"@type": "Role", "schema:author": ORCID,
             "roleName": "https://credit.niso.org/contributor-roles/software/"},
            {"@type": "Person", "givenName": "Luogeng", "familyName": "Hua"}
        ],
        "contributor": [
            {"@type": "Person", "givenName": "Katherine", "familyName": "Johnson"},
            {"@type": "Role", "schema:author": ORCID,
             "roleName": "https://credit.niso.org/contributor-roles/data-curation/"}
        ]
    })
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec_pretty(value).expect("JSON serializes")
}

fn cff(marie: &str) -> Vec<u8> {
    format!(
        "cff-version: 1.2.0\nmessage: Cite it.\ntitle: Example microscopy tools\nversion: 1.0.0\n\
         authors:\n  - given-names: {marie}\n    family-names: Skłodowska-Curie\n    \
         orcid: {ORCID}\n    affiliation: Example Lab\n  - given-names: Luogeng\n    family-names: Hua\n"
    )
    .into_bytes()
}

fn snapshot(config: &str, cff: Vec<u8>) -> Snapshot {
    Snapshot::from([
        ("codemeta.json".into(), Input::Present(bytes(&authority()))),
        ("CITATION.cff".into(), Input::Present(cff)),
        (
            "citesync.toml".into(),
            Input::Present(config.as_bytes().to_vec()),
        ),
    ])
}

#[test]
fn a_person_matched_by_orcid_is_compared_and_rewritten_from_the_authority() -> Result<(), String> {
    let check = |marie| {
        plan(
            &snapshot("source = 'codemeta.json'\n", cff(marie)),
            Options::default(),
            &Default::default(),
        )
    };
    assert!(check("Marie")?.authored.is_empty());
    let findings = check("M.")?.authored;
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(
        (
            findings[0].path.as_str(),
            findings[0].rule.id(),
            findings[0].term.as_deref()
        ),
        ("CITATION.cff", "author-mismatch", Some("author"))
    );

    let config = "source = 'codemeta.json'\n[managed]\n'CITATION.cff' = 'cff'\n";
    let write = plan(
        &snapshot(config, cff("M.")),
        Options {
            write: true,
            ..Options::default()
        },
        &Default::default(),
    )?;
    let [edit] = write.edits.as_slice() else {
        panic!("expected one edit: {:?}", write.edits);
    };
    let text = String::from_utf8_lossy(&edit.bytes);
    assert!(text.contains("given-names: \"Marie\"\n    family-names: \"Skłodowska-Curie\"\n    orcid: \"https://orcid.org/0000-0002-1825-0097\""), "{text}");
    // Rust regenerates the file: the affiliation the authority lacks is gone.
    assert!(!text.contains("affiliation"), "{text}");
    Ok(())
}

/// CodeMeta 3.0 compacts `@id` and `@type` to `id` and `type`; both read the same.
#[test]
fn id_and_type_aliases_export_like_the_at_keywords() -> Result<(), String> {
    let aliased = serde_json::to_string(&authority())
        .map_err(|e| e.to_string())?
        .replace("\"@id\"", "\"id\"")
        .replace("\"@type\"", "\"type\"");
    assert!(aliased.contains("\"type\":\"Role\""));
    for format in [
        "apa",
        "bibtex",
        "cff",
        "codemeta-3.0",
        "csl-json",
        "jsonld",
        "ris",
        "zenodo",
    ] {
        assert_eq!(
            export("codemeta.json", aliased.as_bytes(), format, None)?,
            export("codemeta.json", &bytes(&authority()), format, None)?,
            "{format}"
        );
    }
    Ok(())
}

/// A `Role` links a contribution to a person; it never becomes a person itself, and no
/// format without a role field carries its CRediT name.
#[test]
fn roles_never_become_people_or_reach_other_formats() -> Result<(), String> {
    let source = bytes(&authority());
    let zenodo: Value = serde_json::from_str(&export("codemeta.json", &source, "zenodo", None)?)
        .map_err(|e| e.to_string())?;
    assert_eq!(
        zenodo["creators"].as_array().map(Vec::len),
        Some(2),
        "{zenodo}"
    );
    assert_eq!(
        zenodo["contributors"].as_array().map(Vec::len),
        Some(1),
        "{zenodo}"
    );
    let jsonld: Value = serde_json::from_str(&export("codemeta.json", &source, "jsonld", None)?)
        .map_err(|e| e.to_string())?;
    assert_eq!(
        jsonld["author"].as_array().map(Vec::len),
        Some(2),
        "{jsonld}"
    );
    assert_eq!(
        jsonld["contributor"].as_array().map(Vec::len),
        Some(1),
        "{jsonld}"
    );
    for format in [
        "apa",
        "bibtex",
        "cff",
        "codemeta-3.0",
        "csl-json",
        "endnote",
        "jsonld",
        "ris",
        "zenodo",
    ] {
        let text = export("codemeta.json", &source, format, None)?;
        assert!(
            !text.contains("Role") && !text.contains("credit.niso.org"),
            "{format}: {text}"
        );
    }
    Ok(())
}

/// Zenodo's contributor type is the author's choice: a CRediT role never supplies it.
#[test]
fn a_credit_role_never_chooses_a_zenodo_contributor_type() -> Result<(), String> {
    let zenodo: Value = serde_json::from_str(&export(
        "codemeta.json",
        &bytes(&authority()),
        "zenodo",
        None,
    )?)
    .map_err(|e| e.to_string())?;
    let kinds: Vec<_> = zenodo["contributors"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|person| person.get("type").and_then(Value::as_str))
        .collect();
    assert!(!kinds.is_empty(), "{zenodo}");
    // Missing today ("Zenodo contributor missing type"); a fix may add the generic
    // "Other", never "DataCurator" from the data-curation role.
    assert!(
        kinds
            .iter()
            .all(|kind| matches!(kind, None | Some("Other"))),
        "{zenodo}"
    );
    Ok(())
}

#[test]
fn a_role_whose_person_has_no_orcid_is_dangling() {
    let dangling = |data: &Value| -> Vec<(String, String)> {
        let report = citesync_core::validate(
            [("codemeta.json", Some("codemeta.json"), &bytes(data))],
            citesync_core::ReportFormat::Json,
            "test",
        );
        report["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|finding| finding["rule"] == "role-dangling")
            .map(|finding| {
                (
                    finding["term"].as_str().unwrap_or_default().to_owned(),
                    finding["severity"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    };
    assert!(dangling(&authority()).is_empty());
    let mut unlinked = authority();
    unlinked["author"][0]
        .as_object_mut()
        .expect("author object")
        .remove("@id");
    // Both lists hold a Role that points at the removed ORCID.
    assert_eq!(
        dangling(&unlinked),
        [
            ("author".into(), "warning".into()),
            ("contributor".into(), "warning".into())
        ]
    );
    // A dangling role is a warning only: exports still succeed and drop the role.
    assert!(export("codemeta.json", &bytes(&unlinked), "cff", None).is_ok());
}
