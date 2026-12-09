use citesync_core::export;
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

const CORPUS: &str = include_str!("../../../src/citesync/shared-names.json");

fn nfc(value: &Value) -> Option<String> {
    value.as_str().map(|text| text.nfc().collect())
}

/// Every structured case reads the same from CFF (particle and suffix folded) and from Zenodo's comma form.
#[test]
fn shared_cases_keep_their_parts_from_cff_and_zenodo() -> Result<(), Box<dyn std::error::Error>> {
    let corpus: Value = serde_json::from_str(CORPUS)?;
    let cases = corpus["cases"].as_array().ok_or("corpus has no cases")?;
    let mut wrong = Vec::new();
    for case in cases {
        let expected = [
            &case["codemeta"]["givenName"],
            &case["codemeta"]["familyName"],
        ]
        .map(nfc);
        let cff = format!(
            "cff-version: 1.2.0\nmessage: Test metadata\ntitle: Example Lab\nauthors: {}\n",
            json!([case["cff"]])
        );
        let mut sources = vec![("CITATION.cff", cff)];
        if let Some(name) = case["zenodo_name"].as_str() {
            let zenodo = json!({"title": "Example Lab", "creators": [{"name": name}]});
            sources.push((".zenodo.json", zenodo.to_string()));
        }
        for (path, text) in sources {
            let codemeta: Value =
                serde_json::from_str(&export(path, text.as_bytes(), "codemeta")?)?;
            let author = &codemeta["author"][0];
            let found = [&author["givenName"], &author["familyName"]].map(nfc);
            if found != expected {
                wrong.push(format!(
                    "{} from {path}: {found:?}, expected {expected:?}",
                    case["id"]
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

#[test]
fn citations_split_one_string_people_but_not_groups() -> Result<(), String> {
    let cargo = r#"[package]
name = "lensgrind"
version = "1.4.0"
description = "Optics for hand-ground lenses"
repository = "https://github.com/example/lensgrind"
authors = ["Simon van Lierde <simon@example.org>", "Marie Skłodowska-Curie", "Example Lab"]
"#
    .as_bytes();
    let bib = export("Cargo.toml", cargo, "bibtex")?;
    assert!(
        bib.contains(
            "author = {{van Lierde}, {Simon} and {Sk\u{142}odowska-Curie}, {Marie} and {Example Lab}}"
        ),
        "{bib}"
    );
    let ris = export("Cargo.toml", cargo, "ris")?;
    assert!(ris.contains("AU  - van Lierde, Simon\n"), "{ris}");
    assert!(ris.contains("AU  - Example Lab\n"), "{ris}");
    Ok(())
}

/// A CodeMeta person with a `name` and one part takes the other part from the whole words around it.
#[test]
fn codemeta_name_completes_its_one_part() -> Result<(), Box<dyn std::error::Error>> {
    let corpus: Value = serde_json::from_str(CORPUS)?;
    let cases = corpus["codemeta_partial"]
        .as_array()
        .ok_or("corpus has no codemeta_partial")?;
    let mut wrong = Vec::new();
    for case in cases {
        let codemeta = json!({
            "@context": "https://w3id.org/codemeta/3.0",
            "name": "Example Lab",
            "author": [case["input"]],
        });
        let written: Value = serde_json::from_str(&export(
            "codemeta.json",
            codemeta.to_string().as_bytes(),
            "codemeta",
        )?)?;
        let keys = ["name", "givenName", "familyName"];
        let found = keys.map(|key| nfc(&written["author"][0][key]));
        let expected = keys.map(|key| nfc(&case["expected"][key]));
        if found != expected {
            wrong.push(format!("{}: {found:?}, expected {expected:?}", case["id"]));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

/// A citation needs a family name: a family-first CodeMeta name with only `givenName` gives it.
#[test]
fn citations_read_a_family_first_name_around_its_given_name() -> Result<(), String> {
    let codemeta = r#"{"@context": "https://w3id.org/codemeta/3.0", "name": "Example Lab",
        "author": [{"@type": "Person", "name": "Hua Luogeng", "givenName": "Luogeng"},
                   {"@type": "Person", "name": "A. Lovelace", "givenName": "Ada"}]}"#
        .as_bytes();
    for (format, expected) in [
        ("apa", "Hua, L., & A. Lovelace."),
        ("bibtex", "author = {{Hua}, {Luogeng} and {A. Lovelace}}"),
        ("ris", "AU  - Hua, Luogeng\nAU  - A. Lovelace\n"),
        ("endnote", "%A Hua, Luogeng\n%A A. Lovelace\n"),
        (
            "csl-json",
            r#""family": "Hua",
        "given": "Luogeng""#,
        ),
    ] {
        let text = export("codemeta.json", codemeta, format)?;
        assert!(text.contains(expected), "{format}: {text}");
    }
    let codemeta = r#"{"@context": "https://w3id.org/codemeta/3.0", "name": "Example Lab",
        "author": [{"@type": "Person", "name": "Hua Luogeng", "givenName": "Luogeng"}]}"#
        .as_bytes();
    for (format, expected) in [
        (
            "cff",
            "given-names: \"Luogeng\"\n    family-names: \"Hua\"\n",
        ),
        ("zenodo", r#""name": "Hua, Luogeng""#),
    ] {
        let text = export("codemeta.json", codemeta, format)?;
        assert!(text.contains(expected), "{format}: {text}");
    }
    Ok(())
}
