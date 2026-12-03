use citesync_rust::sync::{SyncRules, plan_repo_sync};

const CFF: &str = "cff-version: 1.2.0\nmessage: Cite this.\nauthors:\n  - given-names: Josiah\n    family-names: Carberry\n  - given-names: Riley\n    family-names: Example\n";
const CODEMETA: &str = r#"{
  "@context": "https://w3id.org/codemeta/4.0",
  "author": [
    {"@type": "Person", "givenName": "Josiah", "familyName": "Carberry", "@id": "0000-0002-1825-0097"},
    {"@type": "Organization", "name": "Example University"}
  ]
}"#;

#[test]
fn replaces_only_the_existing_npm_name_span() -> Result<(), String> {
    let enabled = ["author".into()];
    let rules = SyncRules {
        manifest_write_terms: Some(&enabled),
        ..Default::default()
    };
    for (name, source) in [("CITATION.cff", CFF), ("codemeta.json", CODEMETA)] {
        for author in [r#""Jess Example""#, r#"{ "name" : "Jess Example" }"#] {
            let package = format!(
                "{{\r\n\t\"version\" : \"1.0.0\",\r\n  \"author\": {author},\r\n \"other\": 4.2e1\r\n}}\r\n"
            );
            let plan = plan_repo_sync(name, source, "package.json", &package, &[], true, &rules)?;
            assert_eq!(plan.report.error_count(), 1);
            assert_eq!(plan.fixed, 1);
            let changed = plan.replacement.ok_or("expected an npm author edit")?;
            assert_eq!(changed, package.replace("Jess Example", "Josiah Carberry"));
            let repeat = plan_repo_sync(name, source, "package.json", &changed, &[], true, &rules)?;
            assert_eq!(repeat.report.exit_code(), 0);
            assert_eq!(repeat.fixed, 0);
            assert!(repeat.replacement.is_none());
        }
    }
    Ok(())
}

#[test]
fn replaces_the_npm_name_from_a_single_codemeta_person_or_organization() -> Result<(), String> {
    let enabled = [String::from("author")];
    let rules = SyncRules {
        manifest_write_terms: Some(&enabled),
        ..Default::default()
    };
    for (author, expected) in [
        (
            r#"{"@type":"Person","givenName":"Ada","familyName":"Lovelace"}"#,
            "Ada Lovelace",
        ),
        (
            r#"[{"@type":"Organization","name":"Lens Laboratory"}]"#,
            "Lens Laboratory",
        ),
        (
            r#"[{"@type":"Person","name":"Ada Lovelace"}]"#,
            "Ada Lovelace",
        ),
    ] {
        let source = format!(r#"{{"@context":"https://w3id.org/codemeta/4.0","author":{author}}}"#);
        let original = r#"{"author":"Jess Example"}"#;
        let plan = plan_repo_sync(
            "codemeta.json",
            &source,
            "package.json",
            original,
            &[],
            true,
            &rules,
        )?;
        assert_eq!(plan.fixed, 1, "{author}");
        assert_eq!(
            plan.replacement,
            Some(original.replace("Jess Example", expected))
        );
    }
    Ok(())
}

#[test]
fn refuses_to_move_npm_contact_data_and_requires_opt_in() -> Result<(), String> {
    let enabled = ["author".into()];
    let rules = SyncRules {
        manifest_write_terms: Some(&enabled),
        ..Default::default()
    };
    for author in [
        r#""Jess Example <jess@example.org>""#,
        r#""Jess Example (https://example.org)""#,
        r#"{"name":"Jess Example","email":null}"#,
        r#"{"name":"Jess Example","id":"jess"}"#,
    ] {
        let package = format!("{{\"author\":{author}}}");
        let plan = plan_repo_sync(
            "CITATION.cff",
            CFF,
            "package.json",
            &package,
            &[],
            true,
            &rules,
        )?;
        assert_eq!(plan.report.error_count(), 1);
        assert_eq!(plan.fixed, 0);
        assert!(plan.replacement.is_none());
    }
    let package = r#"{"author":"Jess Example"}"#;
    let without_opt_in = plan_repo_sync(
        "CITATION.cff",
        CFF,
        "package.json",
        package,
        &["author"],
        true,
        &SyncRules::default(),
    )?;
    assert_eq!(without_opt_in.report.error_count(), 1);
    assert!(without_opt_in.replacement.is_none());

    let ambiguous_source = CFF.replace(
        "family-names: Carberry",
        "family-names: Carberry (Personal)",
    );
    let plan = plan_repo_sync(
        "CITATION.cff",
        &ambiguous_source,
        "package.json",
        package,
        &[],
        true,
        &rules,
    )?;
    assert_eq!(plan.report.error_count(), 1);
    assert!(plan.replacement.is_none());

    let agreeing = r#"{"author":"Carberry, Josiah <josiah@example.org>"}"#;
    let plan = plan_repo_sync(
        "codemeta.json",
        CODEMETA,
        "package.json",
        agreeing,
        &[],
        true,
        &rules,
    )?;
    assert_eq!(plan.report.exit_code(), 0);
    assert!(plan.replacement.is_none());

    let duplicate = r#"{"author":{"name":"Jess","name":"Casey"}}"#;
    assert!(
        plan_repo_sync(
            "CITATION.cff",
            CFF,
            "package.json",
            duplicate,
            &[],
            true,
            &rules
        )
        .is_err_and(|error| error.contains("duplicate JSON key"))
    );
    Ok(())
}
