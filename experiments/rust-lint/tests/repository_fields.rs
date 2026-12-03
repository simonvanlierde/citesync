use citesync_rust::sync::plan_sync;
use serde_json::Value;

#[test]
fn repository_remote_spellings_match_without_rewriting() -> Result<(), String> {
    for (source, target) in [
        (
            "ssh://git@github.com:2222/owner/repo.git",
            "https://example@www.GitHub.com/Owner/Repo/tree/main?view=1#readme",
        ),
        (
            "gitlab:group/repo",
            "http://gitlab.com/group/repo/-/blob/tag/main.py",
        ),
        (
            "git@[2001:db8::1]:team/repo.git",
            "https://[2001:db8::1]/team/repo/",
        ),
        (
            "bitbucket:team/repo",
            "https://bitbucket.org/team/repo/src/main",
        ),
    ] {
        let cff = format!("cff-version: 1.2.0\nrepository-code: '{target}' # keep\n");
        let cm =
            serde_json::json!({"@context":"https://w3id.org/codemeta/3.0","codeRepository":source})
                .to_string();
        let held = plan_sync(
            "codemeta.json",
            &cm,
            "CITATION.cff",
            &cff,
            &["codeRepository"],
            true,
        )?;
        assert_eq!(held.report.exit_code(), 0, "{source} vs {target}");
        assert!(held.replacement.is_none());
    }
    Ok(())
}

#[test]
fn repository_edit_keeps_cff_comments_and_clone_spelling() -> Result<(), String> {
    let source = r#"{"@context":"https://w3id.org/codemeta/3.0","codeRepository":"git+ssh://git@gitlab.com:2222/group/lens.git/"}"#;
    let target = "cff-version: 1.2.0\r\nrepository-code: 'git+https://old.example/repo.git' # a clone URL\r\n";
    let plan = plan_sync(
        "codemeta.json",
        source,
        "CITATION.cff",
        target,
        &["codeRepository"],
        true,
    )?;
    assert_eq!(
        plan.replacement,
        Some(target.replace("old.example/repo", "gitlab.com/group/lens")),
    );
    let after = plan.replacement.ok_or("missing CFF edit")?;
    let repeat = plan_sync(
        "codemeta.json",
        source,
        "CITATION.cff",
        &after,
        &["codeRepository"],
        true,
    )?;
    assert!(repeat.replacement.is_none());
    Ok(())
}

#[test]
fn mapped_zenodo_repository_edit_skips_dois_and_keeps_other_identifiers()
-> Result<(), Box<dyn std::error::Error>> {
    let source = "cff-version: 1.2.0\nrepository-code: https://example.org/new\n";
    let target = r#"{"related_identifiers":[{"relation":"isSupplementTo","identifier":"https://doi.org/10.0000/thing"},{"relation":"isSupplementTo","identifier":"https://example.org/old","scheme":"url"},{"relation":"isIdenticalTo","identifier":"https://example.org/other"}]}"#;
    let plan = plan_sync(
        "CITATION.cff",
        source,
        ".zenodo.json",
        target,
        &["codeRepository"],
        true,
    )?;
    let result = plan.replacement.ok_or("missing Zenodo edit")?;
    assert_eq!(result, target.replace("example.org/old", "example.org/new"));
    let parsed: Value = serde_json::from_str(&result)?;
    assert_eq!(parsed["related_identifiers"][1]["scheme"], "url");
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn manifest_source_labels_keep_their_lexical_spelling() -> Result<(), String> {
    let source = r#"{"@context":"https://w3id.org/codemeta/3.0","codeRepository":"https://example.org/new"}"#;
    let target = "[project.urls]\n'Source-code' = 'git+https://example.org/old.git' # pin\nHomepage = 'https://example.org/site'\n";
    let plan = plan_sync(
        "codemeta.json",
        source,
        "pyproject.toml",
        target,
        &["codeRepository"],
        true,
    )?;
    assert_eq!(
        plan.replacement,
        Some(target.replacen("/old.git", "/new.git", 1))
    );
    Ok(())
}

#[test]
fn keyword_append_and_remove_keep_cff_comments_and_style() -> Result<(), String> {
    let source =
        r#"{"@context":"https://w3id.org/codemeta/3.0","keywords":["Alpha","old word","new"]}"#;
    let target = "cff-version: 1.2.0\r\nkeywords:\r\n  - 'ALPHA' # preserve case\r\n  - 'old-word' # preserve comment\r\n  - 'stale'\r\nmessage: 'Use this'\r\n";
    let plan = plan_sync(
        "codemeta.json",
        source,
        "CITATION.cff",
        target,
        &["keywords"],
        true,
    )?;
    let report = serde_json::to_value(&plan.report).map_err(|error| error.to_string())?;
    assert_eq!(
        report["findings"][0]["message"],
        "missing new; extra stale; 'old-word' differs from 'old word' only in separators (compared with codemeta.json)"
    );
    let after = plan.replacement.ok_or("missing CFF edit")?;
    assert_eq!(
        after,
        target
            .replace("'old-word'", "'old word'")
            .replace("'stale'", "'new'")
    );
    let repeated = plan_sync(
        "codemeta.json",
        source,
        "CITATION.cff",
        &after,
        &["keywords"],
        true,
    )?;
    assert!(repeated.replacement.is_none());
    Ok(())
}

#[test]
fn removing_a_cff_keyword_refuses_to_drop_comment() -> Result<(), String> {
    let source = r#"{"@context":"https://w3id.org/codemeta/3.0","keywords":["keep"]}"#;
    for target in [
        "cff-version: 1.2.0\nkeywords:\n  - keep\n  - stale # key detail\n",
        "cff-version: 1.2.0\nkeywords:\n  - keep\n  # key detail\n  - stale\n",
    ] {
        let run = |write| {
            plan_sync(
                "codemeta.json",
                source,
                "CITATION.cff",
                target,
                &["keywords"],
                write,
            )
        };
        assert_eq!(run(false)?.report.exit_code(), 1);
        assert!(run(true).err().is_some_and(|err| err.contains("comment")));
    }
    Ok(())
}

#[test]
fn keyword_json_edit_preserves_retained_bytes() -> Result<(), String> {
    let source = "cff-version: 1.2.0\nkeywords: [alpha, bravo, delta]\n";
    let target = r#"{"@context":"https://w3id.org/codemeta/3.0","keywords":["\u0041LPHA", "bravo", "omega"],"unrelated":"\u0041"}"#;
    let plan = plan_sync(
        "CITATION.cff",
        source,
        "codemeta.json",
        target,
        &["keywords"],
        true,
    )?;
    assert_eq!(plan.replacement, Some(target.replacen("omega", "delta", 1)));
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn cargo_keywords_are_subset_with_separator_equivalence() -> Result<(), String> {
    let source = "[package]\nkeywords = ['Big-data', 'microscopy']\n";
    let target = "cff-version: 1.2.0\nkeywords:\n  - big data\n  - imaging\n";
    let plan = plan_sync(
        "Cargo.toml",
        source,
        "CITATION.cff",
        target,
        &["keywords"],
        true,
    )?;
    let report = serde_json::to_value(&plan.report).map_err(|error| error.to_string())?;
    assert_eq!(report["findings"][0]["rule"], "keywords-not-subset");
    assert_eq!(
        report["findings"][0]["message"],
        "microscopy: in Cargo.toml, not in CITATION.cff"
    );
    assert_eq!(plan.replacement, Some(format!("{target}  - microscopy\n")));
    Ok(())
}
