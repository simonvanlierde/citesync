use citesync_core::{Input, Options, Snapshot, doi, export, generate, plan};

const CFF: &[u8] = include_bytes!("fixtures/CITATION.cff");
const JOURNAL: &[u8] = include_bytes!("fixtures/journal.cff");
const CONFERENCE: &[u8] = include_bytes!("fixtures/conference.cff");
const PREPRINT: &[u8] = include_bytes!("fixtures/arxiv.json");

#[test]
fn bibliography_uses_the_pinned_profile_for_real_documents() -> Result<(), String> {
    for (bytes, entry, container, ris_type, ris_slot) in [
        (JOURNAL, "@article", "journal", "JOUR", "JF"),
        (CONFERENCE, "@inproceedings", "booktitle", "CPAPER", "T2"),
    ] {
        let bib = export("CITATION.cff", bytes, "bibtex", None)?;
        assert!(bib.starts_with(entry), "{bib}");
        assert!(
            bib.contains(&format!("  {container} = {{Ripple Studies}}")),
            "{bib}"
        );
        assert!(bib.contains("  volume = {9}"), "{bib}");
        assert!(bib.contains("  number = {2}"), "{bib}");
        assert!(bib.contains("  pages = {S12--S19}"), "{bib}");
        let ris = export("CITATION.cff", bytes, "ris", None)?;
        assert!(ris.starts_with(&format!("TY  - {ris_type}\n")), "{ris}");
        assert!(
            ris.contains(&format!("{ris_slot}  - Ripple Studies\n")),
            "{ris}"
        );
        assert!(ris.contains("VL  - 9\n"), "{ris}");
        assert!(ris.contains("IS  - 2\n"), "{ris}");
        assert!(ris.contains("SP  - S12\n"), "{ris}");
        assert!(ris.contains("EP  - S19\n"), "{ris}");
    }
    let bib = export("arxiv.json", PREPRINT, "bibtex", None)?;
    assert!(bib.starts_with("@misc"), "{bib}");
    for expected in [
        "  eprint = {2612.00001v2}",
        "  primaryClass = {cs.DL}",
        "  archivePrefix = {arXiv}",
    ] {
        assert!(bib.contains(expected), "{bib}");
    }
    Ok(())
}

#[test]
fn managed_formats_regenerate_only_adopted_files() -> Result<(), String> {
    let mut snapshot = Snapshot::from([
        ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
        (
            "citesync.toml".into(),
            Input::Present(
                b"
source = 'CITATION.cff'
[managed]
'copies/CITATION.cff' = 'cff'
'.zenodo.json' = 'zenodo'
'refs/software.bib' = 'bibtex'
'refs/software.ris' = 'ris'
"
                .to_vec(),
            ),
        ),
    ]);
    let first = plan(
        &snapshot,
        Options {
            write: true,
            ..Default::default()
        },
        &Default::default(),
    )?;
    assert_eq!(first.edits.len(), 4);
    for edit in first.edits {
        snapshot.insert(edit.path, Input::Present(edit.bytes));
    }
    assert!(
        plan(
            &snapshot,
            Options {
                write: true,
                ..Default::default()
            },
            &Default::default()
        )?
        .edits
        .is_empty()
    );
    assert_eq!(snapshot["CITATION.cff"], Input::Present(CFF.to_vec()));
    Ok(())
}

#[test]
fn codemeta_four_requires_an_explicit_version_or_migration() -> Result<(), String> {
    let config = |renderer: &str| {
        Input::Present(
            format!("source = 'CITATION.cff'\n[managed]\n'codemeta.json' = '{renderer}'")
                .into_bytes(),
        )
    };
    let mut snapshot = Snapshot::from([
        ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
        ("citesync.toml".into(), config("codemeta-3.0")),
        ("codemeta.json".into(), Input::Present(br#"{"@context":["https://schema.org","https://w3id.org/codemeta/4.0"],"name":"Previously managed"}"#.to_vec())),
    ]);
    let write = Options {
        write: true,
        ..Default::default()
    };
    assert!(
        plan(&snapshot, write, &Default::default())
            .unwrap_err()
            .contains("explicitly migrate")
    );
    let migrate = plan(
        &snapshot,
        Options {
            migrate_codemeta: true,
            ..write
        },
        &Default::default(),
    )?;
    assert!(String::from_utf8_lossy(&migrate.edits[0].bytes).contains("codemeta/3.0"));
    snapshot.insert("citesync.toml".into(), config("codemeta-4.0"));
    let adopt = plan(&snapshot, write, &Default::default())?;
    assert!(String::from_utf8_lossy(&adopt.edits[0].bytes).contains("codemeta/4.0"));
    Ok(())
}

#[test]
fn dynamic_source_fields_do_not_borrow_from_a_peer() {
    let snapshot = Snapshot::from([
        (
            "pyproject.toml".into(),
            Input::Present(
                b"[project]\nname = 'ripple'\ndynamic = ['authors', 'version']\n".to_vec(),
            ),
        ),
        ("CITATION.cff".into(), Input::Present(CFF.to_vec())),
        (
            "citesync.toml".into(),
            Input::Present(
                b"source = 'pyproject.toml'\n[managed]\n'codemeta.json' = 'codemeta-3.0'".to_vec(),
            ),
        ),
    ]);
    let error = plan(
        &snapshot,
        Options {
            write: true,
            ..Default::default()
        },
        &Default::default(),
    )
    .unwrap_err();
    assert!(
        error.contains("requires a source name and authors"),
        "{error}"
    );
}

#[test]
fn generation_archive_contains_exact_rendered_files() -> Result<(), Box<dyn std::error::Error>> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::{
        collections::BTreeSet,
        io::{Cursor, Read},
    };
    let generated = generate("CITATION.cff", CFF, true, &[], None)?;
    let bytes = STANDARD.decode(generated["zip"].as_str().ok_or("missing archive")?)?;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    let files = generated["files"].as_object().ok_or("missing files")?;
    assert_eq!(
        files.keys().cloned().collect::<BTreeSet<_>>(),
        archive
            .file_names()
            .map(|name| name.map(std::borrow::Cow::into_owned))
            .collect::<Result<BTreeSet<_>, _>>()?
    );
    for (name, output) in files {
        let mut contents = String::new();
        archive.by_name(name)?.read_to_string(&mut contents)?;
        assert_eq!(output.as_str(), Some(contents.as_str()), "{name}");
    }
    Ok(())
}

#[test]
fn generation_and_export_detect_the_format_after_either_separator() -> Result<(), String> {
    for path in [
        "CITATION.cff",
        "docs/CITATION.cff",
        r"docs\CITATION.cff",
        r"C:\project\CITATION.cff",
    ] {
        let generated = generate(path, CFF, false, &[], None)?;
        assert_eq!(
            generated["files"]["CITATION.cff"],
            String::from_utf8_lossy(CFF).as_ref(),
            "{path}"
        );
        assert_eq!(
            generated["files"]["citation.ris"],
            export(path, CFF, "ris", None)?,
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn generation_keeps_authored_cff_bytes_in_the_download() -> Result<(), String> {
    let source = String::from_utf8_lossy(CFF).replace('\n', "\r\n");
    let generated = generate("CITATION.cff", source.as_bytes(), false, &[], None)?;
    assert_eq!(generated["files"]["CITATION.cff"], source);
    Ok(())
}

#[test]
fn draft_keeps_codemeta_extras_and_agent_roles() -> Result<(), String> {
    let source = br#"{
        "@context": "https://w3id.org/codemeta/3.0",
        "name": "Ripple",
        "programmingLanguage": "Rust",
        "author": [
            {"type": "Organization", "name": "Example Lab", "url": "https://example.org"},
            {"type": "Person", "givenName": "Ada", "familyName": "Example", "id": "https://orcid.org/0000-0002-1825-0097"},
            {"type": "Role", "schema:author": "https://orcid.org/0000-0002-1825-0097", "roleName": "Software"},
            {"@type": " Role ", "roleName": "Documentation"}
        ]
    }"#;
    let mut details = citesync_core::details("codemeta.json", source, &[])?;
    assert_eq!(details["authors"][0]["organization"], true);
    details["authors"][0]["family"] = "Example Optics Lab".into();
    let changed: serde_json::Value = serde_json::from_slice(&citesync_core::draft(&details)?)
        .map_err(|error| error.to_string())?;
    assert_eq!(changed["author"][0]["@type"], "Organization");
    assert_eq!(changed["author"][0]["name"], "Example Optics Lab");
    assert_eq!(changed["author"][0]["url"], "https://example.org");
    assert_eq!(
        changed["author"][1]["id"],
        "https://orcid.org/0000-0002-1825-0097"
    );
    assert_eq!(changed["author"][2]["type"], "Role");
    assert_eq!(changed["author"][3]["@type"], " Role ");
    assert_eq!(changed["programmingLanguage"], "Rust");
    Ok(())
}

#[test]
fn static_distribution_metadata_uses_the_mapped_header_values() -> Result<(), String> {
    let bytes = b"Metadata-Version: 2.6\nName: ripple\nVersion: 1.2.0\nAuthor-email: Ada Example <ada@example.org>\nProject-URL: Source, https://example.org/ripple\nLicense-Expression: Apache-2.0\n\nArbitrary body.\n";
    let citation = export("METADATA", bytes, "codemeta", None)?;
    let citation: serde_json::Value =
        serde_json::from_str(&citation).map_err(|error| error.to_string())?;
    assert_eq!(citation["name"], "ripple");
    assert_eq!(citation["version"], "1.2.0");
    assert_eq!(citation["author"][0]["name"], "Ada Example");
    assert_eq!(citation["license"], "https://spdx.org/licenses/Apache-2.0");
    assert_eq!(citation["codeRepository"], "https://example.org/ripple");
    Ok(())
}

#[test]
fn generation_renders_the_same_name_parts_as_the_review() -> Result<(), String> {
    let source = b"[project]\nname = 'lensgrind'\nauthors = [{name = 'Ada Example'}]\n";
    let generated = generate("pyproject.toml", source, false, &[], None)?;
    let cff = generated["files"]["CITATION.cff"]
        .as_str()
        .ok_or("missing CFF")?;
    assert_eq!(generated["review"][0]["given"], "Ada");
    assert_eq!(generated["review"][0]["family"], "Example");
    assert!(cff.contains("given-names: \"Ada\""), "{cff}");
    assert!(cff.contains("family-names: \"Example\""), "{cff}");
    Ok(())
}

#[test]
fn generation_keeps_templates_for_a_family_only_form_name() -> Result<(), String> {
    let details = serde_json::json!({
        "title": "lensgrind",
        "authors": [{"given": "", "family": "Example"}],
    });
    let draft = citesync_core::draft(&details)?;
    let generated = generate("codemeta.json", &draft, false, &[], None)?;
    let templates = &generated["templates"];
    let cargo = templates["Cargo.toml"]
        .as_str()
        .ok_or("missing Cargo template")?;
    let package = templates["package.json"]
        .as_str()
        .ok_or("missing npm template")?;
    assert!(cargo.contains("authors = [\"Example\"]"), "{cargo}");
    assert!(package.contains("\"name\": \"Example\""), "{package}");
    Ok(())
}

#[test]
fn zenodo_regenerates_its_own_lowercase_license() -> Result<(), String> {
    for id in ["Apache-2.0", "MIT"] {
        let cff = format!("{}\nlicense: {id}\n", String::from_utf8_lossy(CFF));
        let zenodo = export("CITATION.cff", cff.as_bytes(), "zenodo", None)?;
        assert!(zenodo.contains(&format!("\"license\": \"{}\"", id.to_lowercase())));
        assert_eq!(
            export(".zenodo.json", zenodo.as_bytes(), "zenodo", None)?,
            zenodo
        );
    }
    Ok(())
}

#[test]
fn zenodo_refuses_license_syntax_beyond_one_id() {
    for value in ["MIT+", "MIT OR Apache-2.0"] {
        let cff = format!("{}\nlicense: {value}\n", String::from_utf8_lossy(CFF));
        assert_eq!(
            export("CITATION.cff", cff.as_bytes(), "zenodo", None),
            Err("Zenodo takes one licence ID, not an expression".into())
        );
    }
}

#[test]
fn cff_license_encodes_only_representable_choices() -> Result<(), String> {
    let cargo = |license| {
        format!(
            "[package]\nname = 'ripple-counter'\nversion = '1.0.0'\nlicense = '{license}'\nauthors = ['Ada Example']\n"
        )
    };
    for (input, expected) in [
        ("MIT", "license: \"MIT\""),
        (
            "MIT OR Apache-2.0",
            "license:\n  - \"MIT\"\n  - \"Apache-2.0\"",
        ),
        (
            "https://example.org/license",
            "license-url: \"https://example.org/license\"",
        ),
    ] {
        let cff = export("Cargo.toml", cargo(input).as_bytes(), "cff", None)?;
        assert!(cff.contains(expected), "{cff}");
        assert_eq!(export("CITATION.cff", cff.as_bytes(), "cff", None)?, cff);
    }
    for input in [
        "MIT AND Apache-2.0",
        "GPL-2.0-only WITH Classpath-exception-2.0",
        "LicenseRef-Example",
    ] {
        assert!(
            matches!(export("Cargo.toml", cargo(input).as_bytes(), "cff", None), Err(error) if error.contains("CFF license")),
            "{input}"
        );
    }
    Ok(())
}

#[test]
fn person_ids_other_than_orcids_do_not_make_a_file_unreadable() -> Result<(), String> {
    let codemeta = |id: &str| {
        format!(
            r#"{{"@context": "https://w3id.org/codemeta/3.0", "@type": "SoftwareSourceCode",
            "name": "Ripple", "version": "1.2.0",
            "author": [{{"@type": "Person", "@id": "{id}", "givenName": "Marie", "familyName": "Skłodowska-Curie"}}],
            "contributor": [{{"@type": "Person", "@id": "{id}", "givenName": "Antonie", "familyName": "van Leeuwenhoek"}}]}}"#
        )
    };
    let mut cases: Vec<(&str, &str, String)> =
        ["#marie", "_:b0", "person-1", "https://orcid.org/person-1"]
            .into_iter()
            .map(|id| ("codemeta.json", id, codemeta(id)))
            .collect();
    cases.push((
        "CITATION.cff",
        "#marie",
        "cff-version: 1.2.0\nmessage: Cite it.\ntitle: Ripple\nversion: 1.2.0\nauthors:\n  - given-names: Marie\n    family-names: Skłodowska-Curie\n    orcid: \"#marie\"\n".into(),
    ));
    cases.push((
        ".zenodo.json",
        "_:b0",
        r#"{"title": "Ripple", "version": "1.2.0", "creators": [{"name": "Skłodowska-Curie, Marie", "orcid": "_:b0"}], "contributors": [{"name": "van Leeuwenhoek, Antonie", "orcid": "_:b0", "type": "Other"}]}"#.into(),
    ));
    for (path, id, text) in cases {
        let bytes = text.as_bytes();
        for format in ["codemeta", "zenodo", "cff", "bibtex", "csl-json"] {
            let out = export(path, bytes, format, None)
                .map_err(|e| format!("{path} {id} {format}: {e}"))?;
            // Only CodeMeta keeps an IRI that is not an ORCID, as the node identifier.
            let kept = format == "codemeta" && id.contains("://");
            assert_eq!(out.contains(id), kept, "{path} {id} {format}: {out}");
        }
        generate(path, bytes, false, &[], None)
            .map_err(|e| format!("{path} {id} generate: {e}"))?;
        let checked = plan(
            &Snapshot::from([(path.into(), Input::Present(bytes.to_vec()))]),
            Options::default(),
            &Default::default(),
        )
        .map_err(|e| format!("{path} {id} check: {e}"))?;
        assert!(
            checked.authored.is_empty(),
            "{path} {id}: {:?}",
            checked.authored
        );
    }
    Ok(())
}

#[test]
fn zenodo_contributors_carry_the_type_zenodo_requires() -> Result<(), String> {
    let source = br#"{"@context": "https://w3id.org/codemeta/3.0", "@type": "SoftwareSourceCode",
        "name": "Ripple", "version": "1.2.0",
        "author": [{"@type": "Person", "givenName": "Hua", "familyName": "Luogeng"}],
        "contributor": [{"@type": "Person", "givenName": "Antonie", "familyName": "van Leeuwenhoek"}]}"#;
    let managed = plan(
        &Snapshot::from([
            ("codemeta.json".into(), Input::Present(source.to_vec())),
            (
                "citesync.toml".into(),
                Input::Present(
                    b"source = 'codemeta.json'\n[managed]\n'.zenodo.json' = 'zenodo'\n".to_vec(),
                ),
            ),
        ]),
        Options {
            write: true,
            ..Default::default()
        },
        &Default::default(),
    )?;
    let generated = generate("codemeta.json", source, false, &[], None)?;
    for (place, text) in [
        ("export", export("codemeta.json", source, "zenodo", None)?),
        (
            "generate",
            generated["files"][".zenodo.json"]
                .as_str()
                .ok_or("generate made no .zenodo.json")?
                .to_owned(),
        ),
        (
            "write",
            String::from_utf8(managed.edits[0].bytes.clone()).map_err(|e| e.to_string())?,
        ),
    ] {
        let data: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let contributors = data["contributors"].as_array().ok_or(place)?;
        assert!(!contributors.is_empty(), "{place}: {text}");
        for contributor in contributors {
            assert_eq!(contributor["type"], "Other", "{place}: {text}");
        }
        // A creator has no type in Zenodo's schema.
        assert_eq!(data["creators"][0].get("type"), None, "{place}: {text}");
    }
    Ok(())
}

#[test]
fn name_only_people_keep_their_order_when_rendered_to_cff() -> Result<(), String> {
    let source = br#"{"@context":"https://w3id.org/codemeta/3.0","name":"T","author":[
        {"@type":"Person","name":"Plato"},
        {"@type":"Person","name":"Robin Sample"},
        {"@type":"Person","givenName":"Ada","familyName":"Example","name":"A. Example"}]}"#;
    let cff = export("codemeta.json", source, "cff", None)?;
    let authors = cff.split_once("authors:\n").map(|(_, rest)| rest);
    assert_eq!(
        authors,
        Some(
            "  -\n    family-names: \"Plato\"\n  -\n    given-names: \"Robin\"\n    family-names: \"Sample\"\n  -\n    given-names: \"Ada\"\n    family-names: \"Example\"\n"
        ),
        "{cff}"
    );
    let organization = br#"{"@context":"https://w3id.org/codemeta/3.0","name":"T","author":[{"@type":"Organization","name":"Lens Lab"}]}"#;
    assert_eq!(
        export("codemeta.json", organization, "cff", None)
            .err()
            .as_deref(),
        Some("the pinned CFF mapping has no slot for an organization author")
    );
    Ok(())
}

#[test]
fn zenodo_creators_keep_order_partial_names_and_bare_orcids() -> Result<(), String> {
    let source = b"cff-version: 1.2.0\nmessage: m\ntitle: T\nauthors:\n  - given-names: Ada\n    orcid: https://orcid.org/0000-0002-1694-233X\n  - given-names: Robin\n    family-names: Sample\n";
    let zenodo: serde_json::Value =
        serde_json::from_str(&export("CITATION.cff", source, "zenodo", None)?)
            .map_err(|e| e.to_string())?;
    assert_eq!(
        zenodo["creators"],
        serde_json::json!([
            {"name": "Ada", "orcid": "0000-0002-1694-233X"},
            {"name": "Sample, Robin"},
        ])
    );
    for orcid in [
        "0000-0002-1825-009A",
        "0000-0002-1825-00977",
        "0000-0002-1825",
    ] {
        // An ORCID with a bad check digit or length is dropped on read, not exported.
        let invalid = format!(
            "cff-version: 1.2.0\nmessage: m\ntitle: T\nauthors:\n  - given-names: Ada\n    orcid: {orcid}\n"
        );
        let zenodo: serde_json::Value =
            serde_json::from_str(&export("CITATION.cff", invalid.as_bytes(), "zenodo", None)?)
                .map_err(|e| e.to_string())?;
        assert_eq!(
            zenodo["creators"],
            serde_json::json!([{"name": "Ada"}]),
            "{orcid}"
        );
    }
    Ok(())
}

#[test]
fn only_zenodo_reads_a_comma_as_family_then_given() -> Result<(), String> {
    for (path, bytes, expected) in [
        (
            ".zenodo.json",
            &br#"{"title":"T","creators":[{"name":"Example, Ada"}]}"#[..],
            serde_json::json!({"@type": "Person", "givenName": "Ada", "familyName": "Example"}),
        ),
        (
            "Cargo.toml",
            b"[package]\nname = 'x'\nauthors = ['Sample, Robin']\n",
            serde_json::json!({"@type": "Person", "name": "Sample, Robin"}),
        ),
    ] {
        let codemeta: serde_json::Value =
            serde_json::from_str(&export(path, bytes, "codemeta", None)?)
                .map_err(|e| e.to_string())?;
        assert_eq!(codemeta["author"], serde_json::json!([expected]), "{path}");
    }
    Ok(())
}

#[test]
fn only_codemeta_accepts_a_single_person_object() -> Result<(), String> {
    let codemeta = br#"{"@context":"https://w3id.org/codemeta/3.0","name":"T","author":{"@type":"Person","name":"Ada Example"}}"#;
    assert!(export("codemeta.json", codemeta, "cff", None)?.contains("family-names: \"Example\""));
    let cff = b"cff-version: 1.2.0\nmessage: m\ntitle: T\nauthors:\n  given-names: Ada\n  family-names: Example\n";
    assert_eq!(
        export("CITATION.cff", cff, "codemeta", None)
            .err()
            .as_deref(),
        Some("author: expected a list of people")
    );
    Ok(())
}

#[test]
fn provider_orcids_need_a_valid_check_digit() -> Result<(), String> {
    let crossref =
        br#"{"message":{"DOI":"10.12345/Example","title":["T"],"type":"journal-article","author":[
        {"given":"Ada","family":"Example","ORCID":"http://orcid.org/0000-0002-1825-0097"},
        {"given":"Robin","family":"Sample","ORCID":"http://orcid.org/0000-0002-1825-0096"},
        {"given":"Lee","family":"Example","ORCID":"https://orcid.org/0000-0002-1694-233X"}]}}"#;
    let report = citesync_core::cite(
        "crossref",
        "10.12345/Example",
        "https://api.crossref.org/works/10.12345%2FExample",
        crossref,
        "csl-json",
    )?;
    let authors = &report["work"]["record"]["author"];
    assert_eq!(authors[0]["orcid"], "0000-0002-1825-0097");
    assert!(authors[1]["orcid"].is_null());
    assert_eq!(authors[2]["orcid"], "0000-0002-1694-233X");
    Ok(())
}

#[test]
fn plain_text_citations_drop_control_and_bidi_characters() -> Result<(), String> {
    let record = br#"{"@context":"https://w3id.org/codemeta/3.0","@type":"SoftwareSourceCode",
        "name":"Lens\u0007grind \u202ereversed\u202c","version":"1.0\u001b[2J",
        "codeRepository":"https://example.org/lens\u2066grind",
        "author":[{"@type":"Person","givenName":"Ada","familyName":"Lens"}]}"#;
    for format in ["apa", "bibtex", "ris", "endnote"] {
        let text = export("codemeta.json", record, format, None)?;
        assert!(text.contains("Lens grind"), "{format}: {text:?}");
        let unsafe_char = |c: char| {
            c != '\n' && c.is_control()
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        };
        assert!(!text.contains(unsafe_char), "{format}: {text:?}");
    }
    Ok(())
}

/// CFF dates are `YYYY-MM-DD` (schema.json `#/definitions/date`) and a reference `year` is an
/// integer. A datetime keeps its date; a year or year-month has no CFF date and is left out.
#[test]
fn cff_dates_are_full_dates_or_left_out() -> Result<(), String> {
    for (published, expected) in [
        ("2026-03-01", Some("2026-03-01")),
        ("2026-03-01T10:00:00Z", Some("2026-03-01")),
        ("2026-03", None),
        ("2026", None),
    ] {
        let codemeta = format!(
            r#"{{"@context":"https://w3id.org/codemeta/3.0","name":"Lens","datePublished":"{published}","author":[{{"@type":"Person","givenName":"Ada","familyName":"Lovelace"}}]}}"#
        );
        let cff = export("codemeta.json", codemeta.as_bytes(), "cff", None)?;
        let line = cff.lines().find(|line| line.starts_with("date-released:"));
        assert_eq!(
            line,
            expected
                .map(|date| format!("date-released: \"{date}\""))
                .as_deref(),
            "{published}: {cff}"
        );
        let notes =
            generate("codemeta.json", codemeta.as_bytes(), false, &[], None)?["notes"].to_string();
        assert_eq!(
            notes.contains("CITATION.cff omits the release date"),
            expected.is_none(),
            "{published}: {notes}"
        );
    }
    let cff = export(
        "CITATION.cff",
        include_bytes!("goldens/cff-article/CITATION.cff"),
        "cff",
        None,
    )?;
    assert!(cff.contains("\n  year: 2026\n"), "{cff}");
    assert!(!cff.contains("date-published"), "{cff}");
    Ok(())
}

/// Zenodo `publication_date` is `YYYY-MM-DD` (https://developers.zenodo.org/#deposit-metadata).
#[test]
fn zenodo_publication_dates_are_full_dates_or_left_out() -> Result<(), String> {
    for (published, expected) in [
        ("2026-03-01", Some("2026-03-01")),
        ("2026-03-01T10:00:00Z", Some("2026-03-01")),
        ("2026-03", None),
        ("2026", None),
    ] {
        let codemeta = format!(
            r#"{{"@context":"https://w3id.org/codemeta/3.0","name":"Lens","license":"MIT","datePublished":"{published}","author":[{{"@type":"Person","givenName":"Ada","familyName":"Lovelace"}}]}}"#
        );
        let zenodo: serde_json::Value = serde_json::from_str(&export(
            "codemeta.json",
            codemeta.as_bytes(),
            "zenodo",
            None,
        )?)
        .map_err(|error| error.to_string())?;
        assert_eq!(
            zenodo["publication_date"].as_str(),
            expected,
            "{published}: {zenodo}"
        );
        let notes =
            generate("codemeta.json", codemeta.as_bytes(), false, &[], None)?["notes"].to_string();
        assert_eq!(
            notes.contains(".zenodo.json omits the release date"),
            expected.is_none(),
            "{published}: {notes}"
        );
    }
    Ok(())
}

/// Zenodo reads `description` as HTML (https://developers.zenodo.org/#deposit-metadata), so
/// plain text is escaped on the way out and unescaped on the way in.
#[test]
fn zenodo_description_is_escaped_html() -> Result<(), String> {
    let cff = include_bytes!("goldens/cff-software/CITATION.cff");
    let zenodo = export("CITATION.cff", cff, "zenodo", None)?;
    assert!(
        zenodo.contains(r#""description": "Grinds &lt;lenses&gt; &amp; polishes them by hand.""#),
        "{zenodo}"
    );
    let back = export(".zenodo.json", zenodo.as_bytes(), "cff", None)?;
    assert!(
        back.contains(r#"abstract: "Grinds <lenses> & polishes them by hand.""#),
        "{back}"
    );
    Ok(())
}

/// CodeMeta types `license` as `@id` (https://w3id.org/codemeta/3.0 and /4.0), so a bare
/// `"MIT"` is a relative IRI. The SPDX licence URL is the IRI, one per OR alternative.
#[test]
fn codemeta_license_is_an_spdx_url() -> Result<(), String> {
    let cargo = include_bytes!("goldens/cargo-crate/Cargo.toml");
    for format in ["codemeta-3.0", "codemeta-4.0"] {
        let doc: serde_json::Value =
            serde_json::from_str(&export("Cargo.toml", cargo, format, None)?)
                .map_err(|error| error.to_string())?;
        assert_eq!(
            doc["license"],
            serde_json::json!([
                "https://spdx.org/licenses/MIT",
                "https://spdx.org/licenses/Apache-2.0"
            ]),
            "{format}"
        );
        let back = export("codemeta.json", doc.to_string().as_bytes(), "cff", None)?;
        assert!(
            back.contains("license:\n  - \"MIT\"\n  - \"Apache-2.0\"\n"),
            "{back}"
        );
    }
    let cff = include_bytes!("goldens/cff-software/CITATION.cff");
    let doc = export("CITATION.cff", cff, "codemeta-3.0", None)?;
    assert!(
        doc.contains(r#""license": "https://spdx.org/licenses/Apache-2.0""#),
        "{doc}"
    );
    Ok(())
}

/// CSL 1.0.2 Appendix III: `article` is the type for preprints; `manuscript` points there.
#[test]
fn csl_preprints_are_articles() -> Result<(), String> {
    let csl: serde_json::Value =
        serde_json::from_str(&export("arxiv.json", PREPRINT, "csl-json", None)?)
            .map_err(|error| error.to_string())?;
    assert_eq!(csl[0]["type"], "article", "{csl}");
    assert_eq!(csl[0]["genre"], "Preprint", "{csl}");
    Ok(())
}

/// A DOI registrant may have dot-separated subdivisions, such as `10.1000.10`
/// (DOI Handbook 2.2.2).
#[test]
fn dois_accept_registrant_subdivisions() {
    for (input, expected) in [
        ("10.5555/ripple", Some("10.5555/ripple")),
        ("10.1000.10/abc", Some("10.1000.10/abc")),
        ("https://doi.org/10.1000.10.2/abc", Some("10.1000.10.2/abc")),
        ("10.1000./abc", None),
        ("10.1000..1/abc", None),
        ("10.1000.x/abc", None),
        ("10.123/abc", None),
    ] {
        assert_eq!(doi(input).as_deref(), expected, "{input}");
    }
}

/// A preferred citation of a type the citation formats do not model cites the software
/// record, as 0.10.0 did; CFF's `data` is a dataset. Types from CFF 1.2.0 `#/definitions/reference`.
#[test]
fn preferred_citations_of_other_types_fall_back_to_the_software() -> Result<(), String> {
    for (kind, csl_type, title) in [
        ("data", "dataset", "Ripple readings"),
        ("software", "software", "Ripple counter"),
        ("book", "software", "Ripple counter"),
        ("report", "software", "Ripple counter"),
        ("thesis", "software", "Ripple counter"),
        ("generic", "software", "Ripple counter"),
    ] {
        let cff = format!(
            "cff-version: 1.2.0\nmessage: Cite it.\ntitle: Ripple counter\nauthors:\n  - given-names: Ada\n    family-names: Lovelace\npreferred-citation:\n  type: {kind}\n  title: Ripple readings\n  authors:\n    - given-names: Ada\n      family-names: Lovelace\n"
        );
        let csl: serde_json::Value =
            serde_json::from_str(&export("CITATION.cff", cff.as_bytes(), "csl-json", None)?)
                .map_err(|error| error.to_string())?;
        assert_eq!(csl[0]["type"], csl_type, "{kind}");
        assert_eq!(csl[0]["title"], title, "{kind}");
        for format in ["bibtex", "ris", "apa", "endnote"] {
            export("CITATION.cff", cff.as_bytes(), format, None)?;
        }
        let bundle = generate("CITATION.cff", cff.as_bytes(), false, &[], None)?;
        let notes: Vec<_> = bundle["notes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .collect();
        assert_eq!(
            notes
                .iter()
                .any(|note| note.ends_with(&format!("preferred citation type {kind:?}."))),
            csl_type == "software",
            "{kind}: {notes:?}"
        );
    }
    Ok(())
}

/// With a `preferred-citation`, the formats pasted into a paper cite the preferred work and
/// the metadata records describe the software. Covers every `export --format` value.
#[test]
fn each_export_format_cites_the_agreed_work() -> Result<(), String> {
    const PREFERRED: &str = "The Ripple Counter";
    const SOFTWARE: &str = "Ripple counter";
    for (format, expected) in [
        ("bibtex", Ok(PREFERRED)),
        ("ris", Ok(PREFERRED)),
        ("csl-json", Ok(PREFERRED)),
        ("apa", Ok(PREFERRED)),
        ("endnote", Ok(PREFERRED)),
        ("jsonld", Ok(SOFTWARE)),
        ("cff", Ok(SOFTWARE)),
        ("codemeta", Ok(SOFTWARE)),
        ("codemeta-3.0", Ok(SOFTWARE)),
        ("codemeta-4.0", Ok(SOFTWARE)),
        ("zenodo", Ok(SOFTWARE)),
        // This CFF lacks the DOI and publisher DataCite needs, so it stops before any title.
        ("datacite", Err("DataCite requires")),
    ] {
        let output = export("CITATION.cff", JOURNAL, format, None);
        match expected {
            Ok(title) => {
                let text = output?;
                // CFF and CodeMeta keep the preferred work nested; the record's own title leads.
                let first = [PREFERRED, SOFTWARE]
                    .into_iter()
                    .filter_map(|title| text.find(title).map(|at| (at, title)))
                    .min();
                assert_eq!(
                    first.map(|(_, title)| title),
                    Some(title),
                    "{format}: {text}"
                );
            }
            Err(needle) => {
                let error = output.expect_err(format);
                assert!(error.contains(needle), "{format}: {error}");
            }
        }
    }
    Ok(())
}

/// `[project.urls]` labels compare after normalisation (lower case, no punctuation or
/// whitespace), and `sourcecode` and `github` are aliases of `source`
/// (https://packaging.python.org/en/latest/specifications/well-known-project-urls/).
#[test]
fn pyproject_url_labels_are_normalised() -> Result<(), String> {
    for label in [
        "Source",
        "source",
        "Repository",
        "REPOSITORY",
        "Homepage",
        "Home Page",
        "home_page",
    ] {
        let pyproject = format!(
            "[build-system]\nrequires = []\n[project]\nname = 'lens'\nauthors = [{{name = 'Ada Lovelace'}}]\n[project.urls]\n\"{label}\" = 'https://example.org/lens'\nDocs = 'https://example.org/docs'\n"
        );
        let cff = export("pyproject.toml", pyproject.as_bytes(), "cff", None)?;
        assert!(
            cff.contains("repository-code: \"https://example.org/lens\""),
            "{label}: {cff}"
        );
    }
    let pyproject = b"[build-system]\nrequires = []\n[project]\nname = 'lens'\nauthors = [{name = 'Ada Lovelace'}]\n[project.urls]\nhomepage = 'https://example.org/home'\nSOURCE = 'https://example.org/lens'\n";
    let cff = export("pyproject.toml", pyproject, "cff", None)?;
    assert!(
        cff.contains("repository-code: \"https://example.org/lens\""),
        "{cff}"
    );
    Ok(())
}

/// `GitHub` and `Source Code` are not in the pep621 row, so they never outrank `Repository`,
/// which the pkg-info row also ranks first.
#[test]
fn pyproject_urls_follow_the_row_order() -> Result<(), String> {
    let pyproject = b"[build-system]\nrequires = []\n[project]\nname = 'lens'\nauthors = [{name = 'Ada Lovelace'}]\n[project.urls]\nRepository = 'https://example.org/lens'\nGitHub = 'https://example.org/mirror'\n";
    let cff = export("pyproject.toml", pyproject, "cff", None)?;
    assert!(
        cff.contains("repository-code: \"https://example.org/lens\""),
        "{cff}"
    );
    Ok(())
}

/// The pinned mapping writes a CFF preferred citation to CodeMeta `referencePublication`.
#[test]
fn codemeta_keeps_the_preferred_citation() -> Result<(), String> {
    let cff = include_bytes!("goldens/cff-article/CITATION.cff");
    for format in ["codemeta-3.0", "codemeta-4.0"] {
        let doc: serde_json::Value =
            serde_json::from_str(&export("CITATION.cff", cff, format, None)?)
                .map_err(|error| error.to_string())?;
        let article = &doc["referencePublication"];
        assert_eq!(article["@type"], "ScholarlyArticle", "{format}: {doc}");
        assert_eq!(article["name"], "The ripple counter", "{format}: {doc}");
        assert_eq!(
            article["identifier"], "https://doi.org/10.5555/ripple-article",
            "{format}: {doc}"
        );
        assert_eq!(article["datePublished"], "2026", "{format}: {doc}");
        assert_eq!(
            article["author"][0]["familyName"], "Skłodowska-Curie",
            "{format}: {doc}"
        );
        assert!(article.get("@context").is_none(), "{format}: {doc}");
    }
    Ok(())
}

fn lint_errors(name: &str, bytes: &[u8]) -> serde_json::Value {
    citesync_core::validate(
        [(name, Some(name), bytes)],
        citesync_core::ReportFormat::Json,
        "0",
    )["summary"]["errors"]
        .clone()
}

#[test]
fn cff_reader_refuses_what_lint_refuses() {
    for (case, text) in [
        (
            "tab-indented continuation",
            "cff-version: 1.2.0\nmessage: m\ntitle: T\nauthors:\n  - given-names: Ada\n\tfamily-names: Example\n",
        ),
        (
            "plain scalar with a colon",
            "cff-version: 1.2.0\nmessage: m\ntitle: T\nabstract: a: b\n",
        ),
        ("lone NUL", "\0"),
        (
            "NUL in a value",
            "cff-version: 1.2.0\nmessage: m\ntitle: T\0\n",
        ),
    ] {
        assert_eq!(lint_errors("CITATION.cff", text.as_bytes()), 1, "{case}");
        let exported = export("CITATION.cff", text.as_bytes(), "codemeta", None);
        assert!(exported.is_err(), "{case}: {exported:?}");
    }
}

#[test]
fn cff_reader_accepts_what_lint_accepts() -> Result<(), String> {
    for (case, text) in [
        (
            "byte order mark",
            "\u{feff}cff-version: 1.2.0\nmessage: m\ntitle: T\nauthors:\n  - given-names: Ada\n    family-names: Example\n",
        ),
        (
            "string tag",
            "cff-version: 1.2.0\nmessage: m\ntitle: !!str T\nauthors:\n  - given-names: Ada\n    family-names: Example\n",
        ),
    ] {
        assert_eq!(lint_errors("CITATION.cff", text.as_bytes()), 0, "{case}");
        let codemeta = export("CITATION.cff", text.as_bytes(), "codemeta", None)?;
        assert!(codemeta.contains(r#""name": "T""#), "{case}: {codemeta}");
    }
    Ok(())
}

#[test]
fn rendered_cff_escapes_characters_yaml_cannot_hold_raw() -> Result<(), String> {
    let specials = (0x7f..=0x9f).chain([0x2028, 0x2029, 0xfeff, 0xfffe, 0xffff, 0x1fffe, 0x10ffff]);
    for code in (0x01..0x20).chain(specials) {
        let Some(ch) = char::from_u32(code) else {
            return Err(format!("U+{code:04X} is not a char"));
        };
        let source = serde_json::json!({
            "@context": "https://w3id.org/codemeta/3.0",
            "name": format!("A{ch}B"),
            "author": [{"@type": "Person", "givenName": "Ada", "familyName": "Example"}],
        })
        .to_string();
        let cff = export("codemeta.json", source.as_bytes(), "cff", None)?;
        assert_eq!(
            lint_errors("CITATION.cff", cff.as_bytes()),
            0,
            "U+{code:04X}: {cff}"
        );
        assert_eq!(
            export("CITATION.cff", cff.as_bytes(), "cff", None)?,
            cff,
            "U+{code:04X}"
        );
    }
    Ok(())
}
