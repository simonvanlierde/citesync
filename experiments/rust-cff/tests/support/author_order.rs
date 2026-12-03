pub const PLANTED: &str = include_str!("../../../../tests/write/planted/CITATION.cff");
pub const ADA: &str = concat!(
    "  - given-names: \"Ada\"\n",
    "    family-names: \"Lovelace\"\n",
    "    orcid: \"https://orcid.org/0000-0002-1825-0097\"\n",
    "    affiliation: \"Analytical Engine\"  # kept: not one of the eight fields\n",
);
pub const ALAN: &str = "  - given-names: \"Alan M.\"\n    family-names: \"Turing\"\n";
pub const GRACE: &str = "  - given-names: \"Grace\"\n    family-names: \"Hopper\"\n";

pub fn check_author_order(
    arrange_authors: impl Fn(&str, &str) -> Result<String, String>,
) -> Result<(), String> {
    let ada = ADA.replacen(
        "  - given-names: \"Ada\"\n",
        "  # note before Ada\n  - given-names: \"Ada\"  # Ada inline\n",
        1,
    );
    let alan = ALAN.replacen(
        "  - given-names: \"Alan M.\"\n",
        "  # note before Alan\n  - given-names: \"Alan M.\"  # Alan inline\n",
        1,
    );
    let planted = PLANTED.replacen("\ndoi:", "\n  # end of the author list\ndoi:", 1);
    let source = planted.replace(&format!("{ADA}{ALAN}"), &format!("{ada}{alan}"));

    // The three author lists emitted by Python for the same adjusted CodeMeta source.
    for (reference_items, preserved_items) in [
        (format!("{ADA}{GRACE}{ALAN}"), format!("{ada}{GRACE}{alan}")),
        (format!("{ALAN}{ADA}"), format!("{alan}{ada}")),
        (format!("{ALAN}{GRACE}{ADA}"), format!("{alan}{GRACE}{ada}")),
    ] {
        let ordered = format!("authors:\n{reference_items}");
        let actual = arrange_authors(&source, &ordered)?;
        let expected = planted.replace(&format!("{ADA}{ALAN}"), &preserved_items);
        assert_eq!(actual, expected);
        assert_eq!(arrange_authors(&actual, &ordered)?, actual);
    }
    Ok(())
}
