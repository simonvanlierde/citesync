use CffStep::{Index, Key};
use citesync_rust::writer::{CffStep, reorder_cff_sequence, splice_cff_scalar};

#[test]
fn edits_the_planted_author_without_changing_trivia() -> Result<(), Box<dyn std::error::Error>> {
    let planted = include_str!("../../../tests/write/planted/CITATION.cff");
    let expected = include_str!("../../../tests/write/expected/CITATION.cff");
    let path = [Key("authors"), Index(1), Key("given-names")];
    assert!(expected.contains(r#"given-names: "Alan""#));
    for newline in ["\n", "\r\n"] {
        let before =
            format!("\u{feff}---\n{planted}...  # closing marker\n").replace('\n', newline);
        let after = splice_cff_scalar(&before, &path, "Alan")?;
        assert_eq!(after, before.replacen(r#""Alan M.""#, r#""Alan""#, 1));
        assert_eq!(splice_cff_scalar(&after, &path, "Alan")?, after);
    }
    Ok(())
}

#[test]
fn scalar_edits_match_all_changes_in_the_planted_python_fixture()
-> Result<(), Box<dyn std::error::Error>> {
    let before = include_str!("../../../tests/write/planted/CITATION.cff");
    let expected = include_str!("../../../tests/write/expected/CITATION.cff");
    let changes: &[(&[CffStep<'_>], &str)] = &[
        (&[Key("version")], "1.2.3"),
        (&[Key("date-released")], "2026-01-15"),
        (&[Key("authors"), Index(1), Key("given-names")], "Alan"),
        (&[Key("doi")], "10.5281/zenodo.1234567"),
        (&[Key("license")], "Apache-2.0"),
        (&[Key("keywords"), Index(3)], "delta"),
    ];
    let mut after = before.to_owned();
    for (path, value) in changes {
        after = splice_cff_scalar(&after, path, value)?;
    }
    assert_eq!(after, expected);
    Ok(())
}

#[test]
fn keeps_quotes_inline_comments_and_trailing_spaces() -> Result<(), Box<dyn std::error::Error>> {
    let path = [Key("name")];
    for (old, value, new) in [
        ("Old Name", "New Name", "New Name"),
        ("Old Name", "null", "'null'"),
        ("'Old Name'", "O'Brien", "'O''Brien'"),
        (r#""Old Name""#, r#"An "Example""#, r#""An \"Example\"""#),
    ] {
        let before = format!("name: {old}  # attached\nother: unchanged  \n");
        assert_eq!(
            splice_cff_scalar(&before, &path, value)?,
            format!("name: {new}  # attached\nother: unchanged  \n")
        );
    }
    Ok(())
}

#[test]
fn refuses_ambiguous_documents_and_non_scalar_paths() {
    let path = [Key("title")];
    for source in [
        "title: [x]\n",
        "title: x\ntitle: y\n",
        "title: &name actual\n",
        "title: !local actual\n",
        "title: first\n---\ntitle: second\n",
        "title: |\n  first\n",
    ] {
        assert!(
            splice_cff_scalar(source, &path, "changed").is_err(),
            "{source:?}"
        );
    }
}

#[test]
fn reorders_author_blocks_and_their_own_comments() -> Result<(), Box<dyn std::error::Error>> {
    let key = [Key("authors")];
    let first =
        "  # first author\n  - given-names: Ada # first inline\n    family-names: Lovelace\n";
    let second =
        "  # second author\n  - given-names: Alan # second inline\n    family-names: Turing\n";
    let tail = "  # whole list\nversion: \"1.0\"\n... # document end\n";
    for newline in ["\n", "\r\n"] {
        let before = format!("\u{feff}---\nauthors:\n{first}{second}{tail}").replace('\n', newline);
        let after = reorder_cff_sequence(&before, &key, &[1, 0])?;
        assert_eq!(
            after,
            format!("\u{feff}---\nauthors:\n{second}{first}{tail}").replace('\n', newline),
        );
        assert_eq!(reorder_cff_sequence(&after, &key, &[0, 1])?, after);
        assert!(reorder_cff_sequence(&after, &key, &[0, 0]).is_err());
    }
    Ok(())
}

#[test]
fn refuses_ambiguous_author_layout_and_partial_orders() {
    let key = [Key("authors")];
    for input in [
        "authors: [{name: Ada}, {name: Alan}]\n",
        "authors:\n  - name: Ada\n\n  # Alan\n  - name: Alan\n",
        "authors:\n  - name: Ada\n  - name: Alan",
    ] {
        assert!(
            reorder_cff_sequence(input, &key, &[1, 0]).is_err(),
            "{input:?}"
        );
    }
    assert!(reorder_cff_sequence("authors:\n  - name: Ada\n  - name: Alan\n", &key, &[1]).is_err());
}
