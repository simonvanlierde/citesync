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
        let csl: Value = serde_json::from_str(&export(
            "codemeta.json",
            codemeta.to_string().as_bytes(),
            "csl-json",
        )?)?;
        let author = &csl[0]["author"][0];
        let found: Vec<_> = ["given", "family", "literal"]
            .iter()
            .map(|key| nfc(&author[*key]))
            .collect();
        let expected = &case["expected"];
        let [name, given, family] =
            ["name", "givenName", "familyName"].map(|key| nfc(&expected[key]));
        // A citation prints a person without a family name whole, as `literal`.
        let expected = match family {
            Some(_) => vec![given, family, None],
            None => vec![None, None, name],
        };
        if found != expected {
            wrong.push(format!("{}: {found:?}, expected {expected:?}", case["id"]));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
