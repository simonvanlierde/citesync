use citesync_rust::sync::{SyncRules, plan_repo_sync};

const SOURCE: &str = "cff-version: 1.2.0\nmessage: Cite this.\nauthors:\n  - given-names: Josiah\n    family-names: Carberry\n  - given-names: Riley\n    family-names: Example\n";

#[test]
fn edits_only_unmatched_author_names_with_opt_in() -> Result<(), String> {
    let enabled = [String::from("author")];
    let rules = SyncRules {
        manifest_write_terms: Some(&enabled),
        ..Default::default()
    };
    for (name, body) in [
        (
            "Cargo.toml",
            "[package]\nauthors = [\n  'Jess Example', # replace\n  \"Riley Example <riley@example.org>\", # retained\n]\n",
        ),
        (
            "typst.toml",
            "[package]\nauthors = [\n  'Jess Example', # replace\n  \"Riley Example <@riley>\", # retained\n]\n",
        ),
        (
            "pyproject.toml",
            "[project]\nauthors = [\n  { name = 'Jess Example' }, # replace\n  { name = \"Riley Example\", email = \"riley@example.org\" }, # retained\n]\n",
        ),
        (
            "pyproject.toml",
            "[[project.authors]]\nname = 'Jess Example' # replace\n\n[[project.authors]]\nname = \"Riley Example\" # retained\nemail = \"riley@example.org\"\n",
        ),
    ] {
        for body in [
            body.to_owned(),
            format!("\u{feff}{}", body.replace('\n', "\r\n")),
        ] {
            let unchecked = plan_repo_sync(
                "CITATION.cff",
                SOURCE,
                name,
                &body,
                &[],
                true,
                &SyncRules::default(),
            )?;
            assert_eq!(unchecked.report.error_count(), 1, "{name} {body}");
            assert!(unchecked.replacement.is_none(), "{name} {body}");

            let plan = plan_repo_sync("CITATION.cff", SOURCE, name, &body, &[], true, &rules)?;
            assert_eq!(plan.report.error_count(), 1, "{name} {body}");
            assert_eq!(plan.fixed, 1, "{name} {body}");
            let edited = plan.replacement.ok_or("expected an author edit")?;
            assert_eq!(edited, body.replace("Jess Example", "Josiah Carberry"));
            let repeated =
                plan_repo_sync("CITATION.cff", SOURCE, name, &edited, &[], true, &rules)?;
            assert_eq!(repeated.report.exit_code(), 0, "{name} {edited}");
            assert!(repeated.replacement.is_none(), "{name} {edited}");
        }
    }
    Ok(())
}

#[test]
fn refuses_author_edits_that_could_move_contact_information_or_trivia() -> Result<(), String> {
    let enabled = [String::from("author")];
    let rules = SyncRules {
        manifest_write_terms: Some(&enabled),
        ..Default::default()
    };
    for (name, body) in [
        (
            "Cargo.toml",
            "[package]\nauthors = ['Jess Example <jess@example.org>', 'Riley Example']\n",
        ),
        (
            "Cargo.toml",
            "[package]\nauthors = ['Riley Example', 'Josiah Carberry']\n",
        ),
        ("Cargo.toml", "[package]\nauthors = ['Jess Example']\n"),
        (
            "Cargo.toml",
            "[workspace.package]\nauthors = ['Jess Example', 'Riley Example']\n[package]\nauthors.workspace = true\n",
        ),
        (
            "typst.toml",
            "[package]\nauthors = ['Jess Example <@jess>', 'Riley Example']\n",
        ),
        (
            "pyproject.toml",
            "[project]\nauthors = [{name = 'Jess Example', email = 'jess@example.org'}, {name = 'Riley Example'}]\n",
        ),
        (
            "pyproject.toml",
            "[project]\ndynamic = ['authors']\nauthors = [{name = 'Jess Example'}, {name = 'Riley Example'}]\n",
        ),
    ] {
        let plan = plan_repo_sync("CITATION.cff", SOURCE, name, body, &[], true, &rules)?;
        assert_eq!(plan.fixed, 0, "{name} {body}");
        assert!(plan.replacement.is_none(), "{name} {body}");
    }
    Ok(())
}

#[test]
fn refuses_to_guess_between_homonyms_on_either_side() -> Result<(), String> {
    let enabled = [String::from("author")];
    let rules = SyncRules {
        manifest_write_terms: Some(&enabled),
        ..Default::default()
    };
    let homonyms = SOURCE.replace(
        "Josiah\n    family-names: Carberry",
        "Riley\n    family-names: Example",
    );
    for (source, previous) in [(&*homonyms, "Jess Example"), (SOURCE, "Riley Example")] {
        for (filename, body) in [
            (
                "Cargo.toml",
                format!(
                    "[package]\nauthors = [\n  '{previous}', # first\n  'Riley Example', # second\n]\n"
                ),
            ),
            (
                "typst.toml",
                format!(
                    "[package]\nauthors = [\n  '{previous}', # first\n  'Riley Example', # second\n]\n"
                ),
            ),
            (
                "pyproject.toml",
                format!(
                    "[project]\nauthors = [\n  {{name = '{previous}'}}, # first\n  {{name = 'Riley Example'}}, # second\n]\n"
                ),
            ),
        ] {
            for body in [
                body.clone(),
                format!("\u{feff}{}", body.replace('\n', "\r\n")),
            ] {
                let plan =
                    plan_repo_sync("CITATION.cff", source, filename, &body, &[], true, &rules)?;
                assert_eq!(plan.report.error_count(), 1, "{filename} {body}");
                assert_eq!(plan.fixed, 0, "{filename} {body}");
                assert!(plan.replacement.is_none(), "{filename} {body}");
            }
        }
    }
    Ok(())
}
