use citesync_rust::new_dataset::create_dataset;
use serde_json::{Value, json};

#[test]
fn preserves_the_selected_shared_fields_in_python_order() -> Result<(), Box<dyn std::error::Error>>
{
    let source = r#"{
        "@context": "https://w3id.org/codemeta/3.0",
        "@type": "SoftwareSourceCode",
        "name": "Lensgrind",
        "description": "Tools for   making optics.",
        "softwareVersion": " 1.2.3 ",
        "author": [{"@type":"Person","givenName":"Josiah","familyName":"Carberry", "id": "0000-0002-1825-0097"}],
        "license": "MIT",
        "keywords": ["optics", "model"]
    }"#;
    let generated = create_dataset(source, Some("4.0"), Some("CC-BY-4.0"))?;
    let expected = json!({
        "@context": "https://w3id.org/codemeta/4.0",
        "@type": "https://schema.org/Dataset",
        "name": "Lensgrind",
        "description": "Tools for making optics.",
        "version": "1.2.3",
        "license": "https://spdx.org/licenses/CC-BY-4.0",
        "author": [{"@type":"Person","givenName":"Josiah","familyName":"Carberry","@id":"https://orcid.org/0000-0002-1825-0097"}],
        "keywords": ["optics", "model"]
    });
    assert_eq!(
        generated.text,
        serde_json::to_string_pretty(&expected)? + "\n"
    );
    assert!(generated.skipped.is_empty());
    assert_eq!(
        create_dataset(source, Some("4.0"), Some("CC-BY-4.0"))?.text,
        generated.text
    );
    Ok(())
}

#[test]
fn license_override_clearly_separates_dataset_licence_from_software()
-> Result<(), Box<dyn std::error::Error>> {
    let source = r#"{"@context":"https://w3id.org/codemeta/3.0","license":["https://example.org/licence(x)","MIT"]}"#;
    let inherited: Value = serde_json::from_str(&create_dataset(source, None, None)?.text)?;
    assert_eq!(
        inherited["license"],
        json!([
            "https://example.org/licence(x)",
            "https://spdx.org/licenses/MIT"
        ])
    );
    let override_: Value = serde_json::from_str(
        &create_dataset(source, None, Some("LicenseRef-Dataset-Access"))?.text,
    )?;
    assert_eq!(override_["license"], "LicenseRef-Dataset-Access");
    let unrepresentable = create_dataset(source, None, Some("MIT AND CC-BY-4.0"))?;
    let value: Value = serde_json::from_str(&unrepresentable.text)?;
    assert!(value.get("license").is_none());
    assert!(unrepresentable.skipped.contains_key("license"));
    Ok(())
}

#[test]
fn does_not_guess_at_contexts_people_or_software_specific_values()
-> Result<(), Box<dyn std::error::Error>> {
    let source = r#"{
        "@context": ["https://example.org/context", null, "https://w3id.org/codemeta/3.0"],
        "author": [{"@type":"Role","roleName":"Software"}, {"name":"Release Group"}],
        "description": {"@value":"not plain text"}, "other": "Unmapped extension"
    }"#;
    let generated = create_dataset(source, None, None)?;
    let value: Value = serde_json::from_str(&generated.text)?;
    assert!(value.get("description").is_none());
    assert_eq!(
        value["author"],
        json!([{"@type":"Person", "name":"Release Group"}])
    );
    for key in ["roles", "description", "other"] {
        assert!(generated.skipped.contains_key(key), "{key}");
    }
    assert!(create_dataset(source, Some("7.0"), None).is_err());
    let dataset = source.replace(
        r#""author":"#,
        r#""@type":"https://schema.org/Dataset","author":"#,
    );
    assert!(create_dataset(&dataset, None, None).is_err());
    assert!(
        create_dataset(
            r#"{"@context":"https://example.org/context","name":"Lensgrind"}"#,
            None,
            None
        )
        .is_err()
    );
    Ok(())
}
