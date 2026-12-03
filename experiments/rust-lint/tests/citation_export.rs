use citesync_rust::{citation_export::render_metadata, named_io::try_repository_export};
use serde_json::json;

const SOFTWARE: &str = include_str!("../../../tests/fixtures/synthetic-agree/codemeta.json");
const DATASET: &str = include_str!("fixtures/citation-export/dataset.codemeta.json");

#[test]
fn repository_exports_preserve_names_and_normalize_ssh_remotes() {
    let data = json!({
        "@context": "https://w3id.org/codemeta/4.0",
        "@type": "SoftwareSourceCode",
        "name": "Field compass",
        "author": [{"@type": "Person", "givenName": "Mira", "name": "Linden Mira"}],
    });
    for remote in [
        "git+ssh://git@codeberg.org:2222/example/field-compass.git",
        "git@codeberg.org:example/field-compass.git",
        "ssh://git@codeberg.org/example/field-compass.git/",
    ] {
        let mut data = data.clone();
        data["codeRepository"] = remote.into();
        let mut request = json!({
            "files": {"codemeta.json": data.to_string()},
            "source": "codemeta.json",
            "format": "bibtex",
        });
        let bibtex = try_repository_export(&request).expect("supported BibTeX export");
        assert_eq!(
            bibtex["text"],
            "@software{field-compass,\n  title = {{Field compass}},\n  author = {{Linden}, {Mira}},\n  repository = {https://codeberg.org/example/field-compass},\n  url = {https://codeberg.org/example/field-compass},\n}\n",
            "{remote}",
        );
        request["format"] = "jsonld".into();
        let jsonld = try_repository_export(&request).expect("supported JSON-LD export");
        let exported: serde_json::Value =
            serde_json::from_str(jsonld["text"].as_str().expect("exported document"))
                .expect("valid JSON-LD output");
        assert_eq!(
            exported["author"],
            json!([{"@type": "Person", "givenName": "Mira", "name": "Linden Mira"}]),
            "JSON-LD keeps the original parts",
        );
        assert_eq!(
            exported["codeRepository"],
            "https://codeberg.org/example/field-compass"
        );
    }
}

#[test]
fn repository_export_declines_text_that_would_be_silently_changed() {
    for title in [
        "Field\u{001b}compass",
        "Field\u{202e}compass",
        "Field\u{2066}compass",
    ] {
        let source = json!({
            "@context": "https://w3id.org/codemeta/4.0",
            "name": title,
        });
        assert!(
            try_repository_export(&json!({
                "files": {"codemeta.json": source.to_string()},
                "source": "codemeta.json",
                "format": "jsonld",
            }))
            .is_none(),
            "{title:?}",
        );
    }
}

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
fn renders_schema_jsonld_as_safe_website_metadata() -> Result<(), Box<dyn std::error::Error>> {
    let source = r##"{
        "@context": "https://w3id.org/codemeta/4.0",
        "name": "Lens toolkit </script>",
        "version": "",
        "softwareVersion": "1.0.0",
        "datePublished": "Oct 2026",
        "license": "(MIT OR Apache-2.0 OR MIT)",
        "author": {"@type": "Organization", "name": "Example Optics Institute"},
        "contributor": [{
            "@type": "Person",
            "@id": "#curie",
            "id": "https://orcid.org/0000-0002-1825-0097",
            "givenName": "Marie",
            "familyName": "Skłodowska-Curie"
        }]
    }"##;
    let report = render_metadata("codemeta.json", source, "jsonld")?;
    assert!(report.notes.is_empty());
    assert!(!report.text.contains('<'));
    assert!(report.text.contains("\\u003c/script>"));
    let data: serde_json::Value = serde_json::from_str(&report.text)?;
    assert_eq!(
        data,
        serde_json::json!({
            "@context": "https://schema.org",
            "@type": "SoftwareSourceCode",
            "name": "Lens toolkit </script>",
            "version": "1.0.0",
            "datePublished": "Oct 2026",
            "license": ["https://spdx.org/licenses/MIT", "https://spdx.org/licenses/Apache-2.0"],
            "author": [{"@type": "Organization", "name": "Example Optics Institute"}],
            "contributor": [{
                "@type": "Person",
                "@id": "https://orcid.org/0000-0002-1825-0097",
                "givenName": "Marie",
                "familyName": "Skłodowska-Curie",
                "name": "Marie Skłodowska-Curie"
            }]
        })
    );
    for (license, expected) in [
        ("LicenseRef-local", serde_json::Value::Null),
        ("MIT AND Apache-2.0", serde_json::Value::Null),
        (
            "https://example.org/license",
            serde_json::json!("https://example.org/license"),
        ),
    ] {
        let source = source
            .replace("(MIT OR Apache-2.0 OR MIT)", license)
            .replace("Oct 2026", "2026-01-19T13:02:54Z");
        let rendered = render_metadata("codemeta.json", &source, "jsonld")?;
        let data: serde_json::Value = serde_json::from_str(&rendered.text)?;
        assert_eq!(data["license"], expected, "{license}");
        assert_eq!(data["datePublished"], "2026-01-19");
    }
    assert_eq!(
        render_metadata("dataset.codemeta.json", DATASET, "jsonld").unwrap_err(),
        "jsonld does not support citation kind 'dataset'",
    );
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

const DATACITE: &str = include_str!("fixtures/citation-export/datacite.codemeta.json");

#[test]
fn renders_datacite_software_byte_for_byte_and_refuses_dataset() -> Result<(), String> {
    let report = render_metadata("codemeta.json", DATACITE, "datacite")?;
    assert_eq!(
        report.text,
        include_str!("fixtures/citation-export/software.datacite.xml")
    );
    assert_eq!(
        report.notes,
        [
            "leaving out roles: no citation export has a field for CodeMeta contribution roles; codemeta.json keeps them"
        ],
    );
    assert_eq!(
        render_metadata("dataset.codemeta.json", DATASET, "datacite").unwrap_err(),
        "datacite does not support citation kind 'dataset'",
    );
    Ok(())
}

#[test]
fn explains_missing_and_unusable_required_datacite_fields() -> Result<(), Box<dyn std::error::Error>>
{
    let base: serde_json::Value = serde_json::from_str(DATACITE)?;
    for (field, replacement, expected) in [
        (
            "identifier",
            serde_json::Value::Null,
            "no file gives a DOI: set `doi` in CITATION.cff or `identifier` in codemeta.json",
        ),
        (
            "author",
            serde_json::json!([{"@type": "Role", "name": "No author"}]),
            "no file gives an author",
        ),
        (
            "publisher",
            serde_json::Value::Null,
            "no file gives a publisher: set `publisher` in codemeta.json",
        ),
        (
            "publisher",
            serde_json::json!({"@type": "Organization", "name": ["not a string"]}),
            "codemeta.json: publisher can't be used: give a name, or an Organization with a name",
        ),
        (
            "datePublished",
            serde_json::Value::Null,
            "no release year: set `date-released` in CITATION.cff or `datePublished` in codemeta.json",
        ),
        (
            "datePublished",
            serde_json::json!("Jan 2026"),
            "codemeta.json: datePublished ('Jan 2026') can't be used: write YYYY, YYYY-MM or YYYY-MM-DD",
        ),
        (
            "name",
            serde_json::json!("\u{0}\u{1}"),
            "no file gives a title",
        ),
    ] {
        let mut source = base.clone();
        source[field] = replacement;
        let err = render_metadata("codemeta.json", &source.to_string(), "datacite").unwrap_err();
        assert_eq!(
            err,
            format!("{expected}, which DataCite requires"),
            "{field}"
        );
    }
    Ok(())
}

#[test]
fn datacite_escapes_licence_attributes_and_preserves_expression_text()
-> Result<(), Box<dyn std::error::Error>> {
    let mut source: serde_json::Value = serde_json::from_str(DATACITE)?;
    for (licence, expected) in [
        (
            "https://example.org/license?tag=\"x\"&y=1",
            "<rights rightsURI=\"https://example.org/license?tag=&quot;x&quot;&amp;y=1\" />",
        ),
        ("MIT OR Apache-2.0", "<rights>MIT OR Apache-2.0</rights>"),
        ("LicenseRef-example", "<rights>LicenseRef-example</rights>"),
    ] {
        source["license"] = serde_json::json!(licence);
        let report = render_metadata("codemeta.json", &source.to_string(), "datacite")?;
        assert!(report.text.contains(expected), "{licence}");
    }
    Ok(())
}
