use citesync_rust::citation_export::render_metadata;

const SOFTWARE: &str = include_str!("../../../tests/fixtures/synthetic-agree/codemeta.json");
const DATASET: &str = include_str!("fixtures/citation-export/dataset.codemeta.json");

#[test]
fn renders_the_python_citation_fixtures_byte_for_byte() -> Result<(), String> {
    for (name, source, kind, expected) in [
        (
            "codemeta.json",
            SOFTWARE,
            "bibtex",
            include_str!("fixtures/citation-export/software.bib"),
        ),
        (
            "codemeta.json",
            SOFTWARE,
            "ris",
            include_str!("fixtures/citation-export/software.ris"),
        ),
        (
            "dataset.codemeta.json",
            DATASET,
            "bibtex",
            include_str!("fixtures/citation-export/dataset.bib"),
        ),
        (
            "dataset.codemeta.json",
            DATASET,
            "ris",
            include_str!("fixtures/citation-export/dataset.ris"),
        ),
    ] {
        let rendered = render_metadata(name, source, kind)?;
        assert_eq!(rendered.text, expected, "{name} {kind}");
        if name.starts_with("dataset.") {
            assert_eq!(
                rendered.notes,
                [
                    "leaving out roles: no citation export has a field for CodeMeta contribution roles; codemeta.json keeps them"
                ]
            );
        } else {
            assert!(rendered.notes.is_empty());
        }
    }
    Ok(())
}

#[test]
fn does_not_treat_a_named_role_as_an_author_or_emit_an_invalid_date() -> Result<(), String> {
    let source = r#"{
        "@context": "https://w3id.org/codemeta/4.0",
        "name": "Lens toolkit",
        "datePublished": "2023-02-29",
        "author": [{"@type": "Role", "name": "Software"}],
        "description": "one\n\u001b[0m\ntwo",
        "identifier": "swh:1:dir:0000000000000000000000000000000000000000;origin=https://example.org/\u001b[0m"
    }"#;
    let ris = render_metadata("codemeta.json", source, "ris")?;
    assert!(!ris.text.contains("AU  -") && !ris.text.contains("PY  -"));
    assert!(!ris.text.contains('\u{001b}'));
    assert!(
        !render_metadata("codemeta.json", source, "bibtex")?
            .text
            .contains("swhid =")
    );
    assert_eq!(ris.notes.len(), 2);
    assert!(ris.notes[0].contains("release date omitted"));
    assert!(ris.notes[1].contains("leaving out roles"));
    assert!(render_metadata("CITATION.cff", source, "ris").is_err());
    assert!(render_metadata("codemeta.json", source, "datacite").is_err());
    Ok(())
}

#[test]
fn renders_csl_json_for_software_and_dataset_subtypes() -> Result<(), String> {
    let subtype = include_str!("fixtures/citation-export/dataset-subtype.codemeta.json");
    for (name, source, expected) in [
        (
            "codemeta.json",
            SOFTWARE,
            include_str!("fixtures/citation-export/software.csl.json"),
        ),
        (
            "dataset.codemeta.json",
            DATASET,
            include_str!("fixtures/citation-export/dataset.csl.json"),
        ),
        (
            "dataset.codemeta.json",
            subtype,
            include_str!("fixtures/citation-export/dataset-subtype.csl.json"),
        ),
    ] {
        let rendered = render_metadata(name, source, "csl-json")?;
        assert_eq!(rendered.text, expected);
        assert_eq!(rendered.notes.len(), usize::from(source == DATASET));
    }
    Ok(())
}

#[test]
fn renders_apa_for_software_only() -> Result<(), String> {
    let rendered = render_metadata("codemeta.json", SOFTWARE, "apa")?;
    assert_eq!(
        rendered.text,
        include_str!("fixtures/citation-export/software.apa.txt")
    );
    assert!(rendered.notes.is_empty());
    assert_eq!(
        render_metadata("dataset.codemeta.json", DATASET, "apa").unwrap_err(),
        "apa does not support citation kind 'dataset'",
    );

    let source = r#"{
        "@context": "https://w3id.org/codemeta/4.0",
        "name": "Réglage",
        "author": [{"@type": "Person", "givenName": "élise anne-Marie", "familyName": "Curie"}],
        "datePublished": "2026",
        "codeRepository": "https://example.org/tune"
    }"#;
    let rendered = render_metadata("codemeta.json", source, "apa")?;
    assert_eq!(
        rendered.text,
        "Curie, É. A.-M. (2026). Réglage [Computer software]. https://example.org/tune\n"
    );
    Ok(())
}

#[test]
fn renders_endnote_for_software_byte_for_byte() -> Result<(), String> {
    for (source, expected) in [
        (
            SOFTWARE,
            include_str!("fixtures/citation-export/software.enw"),
        ),
        (
            include_str!("fixtures/citation-export/endnote.codemeta.json"),
            include_str!("fixtures/citation-export/endnote.enw"),
        ),
    ] {
        let rendered = render_metadata("codemeta.json", source, "endnote")?;
        assert_eq!(rendered.text, expected);
        assert!(rendered.notes.is_empty());
    }
    assert_eq!(
        render_metadata("dataset.codemeta.json", DATASET, "endnote").unwrap_err(),
        "endnote does not support citation kind 'dataset'",
    );
    Ok(())
}
