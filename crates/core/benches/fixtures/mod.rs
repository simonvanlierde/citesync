//! Generated inputs shared by the benches and the scaling test, so neither keeps large files.

/// A CFF file with `authors` people, about 140 bytes each (400 authors: 55.6 kB).
pub fn cff(authors: usize) -> String {
    let mut text = String::from(
        "cff-version: 1.2.0\nmessage: Cite this.\ntitle: River notebook\nversion: 1.0.0\nlicense: MIT\nauthors:\n",
    );
    for i in 0..authors {
        text.push_str(&format!(
            "  - family-names: Carberry{i}\n    given-names: Josiah\n    orcid: \"https://orcid.org/0000-0002-1825-0097\"\n    affiliation: Brown University\n"
        ));
    }
    text
}

/// A CodeMeta 3.0 file with `authors` people.
pub fn codemeta(authors: usize) -> String {
    let author: Vec<_> = (0..authors)
        .map(|i| {
            serde_json::json!({
                "@type": "Person",
                "givenName": "Josiah",
                "familyName": format!("Carberry{i}"),
                "@id": "https://orcid.org/0000-0002-1825-0097",
                "affiliation": {"@type": "Organization", "name": "Brown University"},
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "@context": "https://w3id.org/codemeta/3.0",
        "@type": "SoftwareSourceCode",
        "name": "River notebook",
        "version": "1.0.0",
        "license": "https://spdx.org/licenses/MIT",
        "author": author,
    }))
    .expect("a JSON value serializes")
}
