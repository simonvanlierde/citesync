#![cfg(feature = "writer")]

use std::io;
use std::process::{Command, Output};

// Captured with Python's lookup CLI against the same pinned mapping.
const AUTHOR: &str = r#"{
  "mapping": {
    "tag": "v0.11.0",
    "commit": "86ad9d152abcbe7237f104661bbae8aaa522ff6e"
  },
  "fields": {
    "author": {
      "CITATION.cff": "authors[]",
      "codemeta.json": "author[]",
      ".zenodo.json": "creators[]",
      "pyproject.toml": "project.authors[]",
      "Cargo.toml": "package.authors[]",
      "package.json": "author"
    },
    "author.givenName": {
      "CITATION.cff": "authors[].given-names",
      "codemeta.json": "author[].givenName",
      ".zenodo.json": "creators[].name",
      "pyproject.toml": "project.authors[].name",
      "Cargo.toml": "package.authors[]",
      "package.json": "author.name"
    },
    "author.familyName": {
      "CITATION.cff": "authors[].family-names",
      "codemeta.json": "author[].familyName",
      ".zenodo.json": "creators[].name",
      "pyproject.toml": "project.authors[].name",
      "Cargo.toml": "package.authors[]",
      "package.json": "author.name"
    },
    "author.@id": {
      "CITATION.cff": "authors[].orcid",
      "codemeta.json": "author[].@id",
      ".zenodo.json": "creators[].orcid",
      "pyproject.toml": null,
      "Cargo.toml": null,
      "package.json": null
    },
    "author.name": {
      "CITATION.cff": null,
      "codemeta.json": "author[].name",
      ".zenodo.json": null,
      "pyproject.toml": null,
      "Cargo.toml": null,
      "package.json": null
    },
    "author.resourceType": {
      "CITATION.cff": null,
      "codemeta.json": "author[].@type",
      ".zenodo.json": null,
      "pyproject.toml": null,
      "Cargo.toml": null,
      "package.json": null
    }
  }
}
"#;

const ALIAS: &str = r#"{
  "mapping": {
    "tag": "v0.11.0",
    "commit": "86ad9d152abcbe7237f104661bbae8aaa522ff6e"
  },
  "fields": {
    "author.givenName": {
      "CITATION.cff": "authors[].given-names",
      "codemeta.json": "author[].givenName",
      ".zenodo.json": "creators[].name",
      "pyproject.toml": "project.authors[].name",
      "Cargo.toml": "package.authors[]",
      "package.json": "author.name"
    }
  }
}
"#;

const NO_MATCH: &str = r#"{
  "mapping": {
    "tag": "v0.11.0",
    "commit": "86ad9d152abcbe7237f104661bbae8aaa522ff6e"
  },
  "fields": {}
}
"#;

fn lookup(args: &[&str]) -> io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
        .arg("lookup")
        .args(args)
        .output()
}

#[test]
fn lookup_matches_the_reference_stdout() -> io::Result<()> {
    for (args, expected) in [
        (&["author"][..], AUTHOR),
        (&["  GiVeN-NaMeS  "][..], ALIAS),
        (&["no-such-mapped-field"][..], NO_MATCH),
        (&["--", "--no-such-mapped-field"][..], NO_MATCH),
    ] {
        let output = lookup(args)?;
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        assert!(output.stderr.is_empty(), "{args:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "{args:?}"
        );
    }
    Ok(())
}

#[test]
fn lookup_lists_all_fields_without_an_operand() -> Result<(), Box<dyn std::error::Error>> {
    let unspecified = lookup(&[])?;
    let explicit = lookup(&[""])?;
    assert_eq!(unspecified.status.code(), Some(0));
    assert!(unspecified.stderr.is_empty());
    assert_eq!(unspecified.stdout, explicit.stdout);
    let response: serde_json::Value = serde_json::from_slice(&unspecified.stdout)?;
    let fields = response["fields"]
        .as_object()
        .ok_or("missing lookup fields")?;
    assert_eq!(fields.keys().next().map(String::as_str), Some("name"));
    assert!(fields.len() > 15);
    Ok(())
}

#[test]
fn lookup_usage_errors_use_the_public_json_envelope() -> Result<(), Box<dyn std::error::Error>> {
    let output = lookup(&["author", "extra"])?;
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stderr.is_empty());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["tool"]["name"], "citesync");
    assert_eq!(
        report["errors"][0]["message"],
        "unrecognized arguments: extra"
    );
    assert_eq!(report["errors"][0]["help"], "see `citesync lookup --help`");
    assert!(report.get("fields").is_none());
    Ok(())
}
