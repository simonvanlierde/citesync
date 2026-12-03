use citesync_rust::sync::plan_sync;
use serde_json::{Value, json};

const TARGET: &str = include_str!("../../../tests/write/planted/CITATION.cff");
const SOURCE: &str = include_str!("../../../tests/fixtures/synthetic-agree/codemeta.json");

#[test]
fn syncs_a_real_cff_author_list_without_losing_trivia() -> Result<(), Box<dyn std::error::Error>> {
    let source = reordered_source()?;
    let input = TARGET
        .replace(
            "  - given-names: \"Ada\"",
            "  # first author\n  - given-names: \"Ada\" # Ada's name",
        )
        .replace(
            "  - given-names: \"Alan M.\"",
            "  # second author\n  - given-names: \"Alan M.\"",
        );
    let plan = plan_sync(
        "codemeta.json",
        &source,
        "CITATION.cff",
        &input,
        &["author"],
        true,
    )?;
    let output = plan.replacement.ok_or("no author edit")?;
    let (header, after_header) = input.split_once("authors:\n").ok_or("missing author key")?;
    let (actors, tail) = after_header.split_once("doi:").ok_or("missing DOI key")?;
    let (first, second) = actors
        .split_once("  # second author\n")
        .ok_or("missing second author")?;
    let first = first.replacen("\"Ada\"", "\"Ada M.\"", 1);
    let insert = concat!(
        "  - given-names: \"Grace\"\n",
        "    family-names: \"Hopper\"\n"
    );
    assert_eq!(
        output,
        format!("{header}authors:\n  # second author\n{second}{insert}{first}doi:{tail}")
    );
    let repeated = plan_sync(
        "codemeta.json",
        &source,
        "CITATION.cff",
        &output,
        &["author"],
        true,
    )?;
    assert_eq!(repeated.report.exit_code(), 0);
    assert!(repeated.replacement.is_none());
    Ok(())
}

#[test]
fn mismatched_orcids_and_removals_do_not_yield_edits() -> Result<(), String> {
    let source = json!({
        "@context": "https://w3id.org/codemeta/4.0",
        "author": [{"givenName": "Ada", "familyName": "Lovelace", "@id": "0000-0001-5109-3700"}]
    })
    .to_string();
    let target = "cff-version: 1.2.0\nauthors:\n  - given-names: Ada\n    family-names: Lovelace\n    orcid: https://orcid.org/0000-0002-1825-0097\n";
    assert!(
        plan_sync(
            "codemeta.json",
            &source,
            "CITATION.cff",
            target,
            &["author"],
            true
        )
        .is_err()
    );
    let check = plan_sync(
        "codemeta.json",
        &source,
        "CITATION.cff",
        target,
        &["author"],
        false,
    )?;
    assert_eq!(check.report.exit_code(), 1);
    assert!(check.replacement.is_none());
    let source = source.replace("0000-0001-5109-3700", "0000-0002-1825-0097");
    let target = format!(
        "{target}  - given-names: Grace\n    family-names: Hopper\n    affiliation: First College # must stay attached\n"
    );
    assert!(
        plan_sync(
            "codemeta.json",
            &source,
            "CITATION.cff",
            &target,
            &["author"],
            true
        )
        .is_err_and(|error| error.contains("will not remove"))
    );
    Ok(())
}

fn reordered_source() -> Result<String, Box<dyn std::error::Error>> {
    let mut source: Value = serde_json::from_str(SOURCE)?;
    let authors = source["author"]
        .as_array_mut()
        .ok_or("missing author array")?;
    authors.swap(0, 1);
    authors[0]["givenName"] = "Alan M.".into();
    authors[1]["givenName"] = "Ada M.".into();
    authors.insert(
        1,
        json!({"@type": "Person", "givenName": "Grace", "familyName": "Hopper"}),
    );
    Ok(serde_json::to_string(&source)?)
}

#[test]
fn given_only_author_does_not_drive_an_edit() {
    let source = r#"{"@context":"https://w3id.org/codemeta/4.0","author":[{"givenName":"Ada","@id":"0000-0002-1825-0097"}]}"#;
    let target =
        "cff-version: 1.2.0\nauthors:\n  - given-names: Ada\n    family-names: Lovelace # keep\n";
    assert!(
        plan_sync(
            "codemeta.json",
            source,
            "CITATION.cff",
            target,
            &["author"],
            true
        )
        .is_err_and(|error| error.contains("explicit author family name"))
    );
}

#[test]
fn same_name_does_not_pick_an_identity_when_source_has_homonyms() -> Result<(), String> {
    let source = json!({
        "@context": "https://w3id.org/codemeta/4.0",
        "author": [
            {"givenName": "Ada", "familyName": "Lovelace", "@id": "0000-0001-5109-3700"},
            {"givenName": "Ada", "familyName": "Lovelace", "@id": "0000-0002-1825-0097"}
        ]
    });
    let target = "cff-version: 1.2.0\nauthors:\n  - given-names: Ada\n    family-names: Lovelace\n    affiliation: First College # must stay attached\n";
    assert!(
        plan_sync(
            "codemeta.json",
            &source.to_string(),
            "CITATION.cff",
            target,
            &["author"],
            true
        )
        .is_err_and(|error| error.contains("ambiguous"))
    );
    Ok(())
}

#[test]
fn codemeta_rename_keeps_existing_orcid_alias_and_extra_fields()
-> Result<(), Box<dyn std::error::Error>> {
    let source = "cff-version: 1.2.0\nauthors:\n  - given-names: Ada M.\n    family-names: Lovelace\n    orcid: https://orcid.org/0000-0002-1825-0097\n";
    let target = r##"{"@context":"https://w3id.org/codemeta/4.0","author":[{"givenName":"Ada","familyName":"Lovelace","@id":"#ada","id":"0000-0002-1825-0097","affiliation":{"name":"Analytical Engine"}}]}"##;
    let edit = plan_sync(
        "CITATION.cff",
        source,
        "codemeta.json",
        target,
        &["author"],
        true,
    )?;
    assert_eq!(
        edit.replacement.as_deref(),
        Some(target.replacen("\"Ada\"", "\"Ada M.\"", 1).as_str()),
    );
    Ok(())
}
