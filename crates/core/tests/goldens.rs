//! Golden exports: every case under `goldens/` runs through every export format.
//!
//! Each case directory holds one source document and an `expected/` directory with
//! one file per format. A format the source can't produce has a `.err` file with the
//! error text instead. Run `CITESYNC_BLESS=1 cargo test -p citesync-core --test goldens`
//! to rewrite the expected files after a deliberate change, then review the diff.

use citesync_core::{export, generate};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Every `citesync export --format` value, except the `codemeta` alias of `codemeta-3.0`,
/// with the file name of its expected output.
const FORMATS: &[(&str, &str)] = &[
    ("apa", "citation.apa.txt"),
    ("bibtex", "citation.bib"),
    ("cff", "CITATION.cff"),
    ("codemeta-3.0", "codemeta-3.0.json"),
    ("codemeta-4.0", "codemeta-4.0.json"),
    ("csl-json", "citation.csl.json"),
    ("datacite", "citation.datacite.xml"),
    ("endnote", "citation.enw"),
    ("jsonld", "schema.jsonld"),
    ("ris", "citation.ris"),
    ("zenodo", "zenodo.json"),
];

/// Goldens that record a known bug another branch is fixing. A mismatch here is
/// expected once that fix lands: re-bless and review the diff.
/// `*` covers every file of the case.
const EXPECTED_TO_CHANGE: &[(&str, &str, &str)] = &[
    // CodeMeta local @id treated as ORCID: CRediT Matrix's `#credit-matrix-person-2`
    // fails every format with "invalid ORCID".
    (
        "codemeta-credit-matrix",
        "*",
        "CodeMeta local @id treated as ORCID",
    ),
    // Zenodo contributor missing `type`: Zenodo refuses a contributor without one.
    (
        "codemeta-publisher",
        "zenodo.json",
        "Zenodo contributor missing type",
    ),
    (
        "npm-package",
        "zenodo.json",
        "Zenodo contributor missing type",
    ),
    // Name splitting with particles: CFF `name-particle: van` is dropped, so the family
    // name reads "Leeuwenhoek" in every format.
    ("cff-software", "*", "name splitting with particles"),
    // Name splitting with particles: one-string names split at the last space
    // ("Antonie van" / "Leeuwenhoek", "Hua" / "Luogeng"), and citation exports keep
    // them whole ("Marie Skłodowska-Curie, & Example Lab.") where 0.10.0 split them.
    ("npm-package", "*", "name splitting with particles"),
    ("cargo-crate", "*", "name splitting with particles"),
    ("pyproject-package", "*", "name splitting with particles"),
];

fn cases() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens");
    let mut cases: Vec<_> = fs::read_dir(root)
        .expect("tests/goldens is readable")
        .map(|entry| entry.expect("case entry").path())
        .filter(|path| path.is_dir())
        .collect();
    cases.sort();
    assert!(!cases.is_empty(), "no golden cases");
    cases
}

/// The one source document in a case directory.
fn source(case: &Path) -> (String, Vec<u8>) {
    let files: Vec<_> = fs::read_dir(case)
        .expect("case is readable")
        .map(|entry| entry.expect("source entry").path())
        .filter(|path| path.is_file())
        .collect();
    let [file] = files.as_slice() else {
        panic!(
            "{}: expected one source file, found {files:?}",
            case.display()
        );
    };
    let name = file
        .file_name()
        .and_then(|name| name.to_str())
        .expect("UTF-8 file name")
        .to_owned();
    (name, fs::read(file).expect("source is readable"))
}

fn bless() -> bool {
    std::env::var_os("CITESYNC_BLESS").is_some()
}

/// Compares `actual` with the checked-in file, or rewrites it when blessing.
/// Returns a failure line instead of panicking so one run reports every mismatch.
fn check(case: &str, expected: &Path, actual: &str) -> Option<String> {
    if bless() {
        fs::create_dir_all(expected.parent()?).expect("expected dir is writable");
        fs::write(expected, actual).expect("golden is writable");
        return None;
    }
    let want = fs::read_to_string(expected).unwrap_or_default();
    if want == actual {
        return None;
    }
    let name = expected.file_name()?.to_string_lossy();
    let known = EXPECTED_TO_CHANGE
        .iter()
        .filter(|(c, file, _)| *c == case && (*file == "*" || name.starts_with(file)))
        .map(|(_, _, bug)| format!(" (expected to change: {bug}; re-bless and review)"))
        .collect::<String>();
    let diff = similar_lines(&want, actual);
    Some(format!("{case}/expected/{name} differs{known}:\n{diff}"))
}

fn similar_lines(want: &str, got: &str) -> String {
    let want: Vec<_> = want.lines().collect();
    let got: Vec<_> = got.lines().collect();
    let line = want
        .iter()
        .zip(&got)
        .position(|(a, b)| a != b)
        .unwrap_or(want.len().min(got.len()));
    format!(
        "  first difference at line {}\n  - {}\n  + {}",
        line + 1,
        want.get(line).unwrap_or(&"<end>"),
        got.get(line).unwrap_or(&"<end>")
    )
}

/// Writes or checks `<file>` on success and `<file>.err` on failure, and removes the
/// other one when blessing, so a case never holds both.
fn check_result(
    case: &str,
    dir: &Path,
    file: &str,
    result: &Result<String, String>,
) -> Vec<String> {
    let ok = dir.join(file);
    let err = dir.join(format!("{file}.err"));
    let (path, text, stale) = match result {
        Ok(text) => (&ok, text.clone(), &err),
        Err(error) => (&err, format!("{error}\n"), &ok),
    };
    if bless() {
        let _ = fs::remove_file(stale);
    } else if stale.exists() {
        return vec![format!(
            "{case}: {} exists but the export {}",
            stale.display(),
            if result.is_ok() {
                "succeeded"
            } else {
                "failed"
            }
        )];
    }
    check(case, path, &text).into_iter().collect()
}

#[test]
fn every_case_matches_its_golden_for_every_format() {
    let mut failures = Vec::new();
    for case in cases() {
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let (file, bytes) = source(&case);
        let dir = case.join("expected");
        for (format, golden) in FORMATS {
            let result = export(&file, &bytes, format);
            failures.extend(check_result(&name, &dir, golden, &result));
        }
        // `codemeta` is an alias of `codemeta-3.0`.
        assert_eq!(
            export(&file, &bytes, "codemeta"),
            export(&file, &bytes, "codemeta-3.0"),
            "{name}"
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// `generate` bundles the same exports under its own file names, plus notes, a name
/// review and package templates. Its golden lists the file names; each file must
/// equal the case's export golden, or the authored source when it is that file.
#[test]
fn generate_bundles_the_export_goldens() {
    const BUNDLED: &[(&str, &str)] = &[
        ("CITATION.cff", "CITATION.cff"),
        ("codemeta.json", "codemeta-3.0.json"),
        (".zenodo.json", "zenodo.json"),
        ("citation.bib", "citation.bib"),
        ("citation.csl.json", "citation.csl.json"),
        ("citation.apa.txt", "citation.apa.txt"),
        ("schema.jsonld", "schema.jsonld"),
        ("citation.datacite.xml", "citation.datacite.xml"),
        ("citation.ris", "citation.ris"),
        ("citation.enw", "citation.enw"),
    ];
    let mut failures = Vec::new();
    for case in cases() {
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let (file, bytes) = source(&case);
        let dir = case.join("expected");
        let result = generate(&file, &bytes, false).map(|mut bundle| {
            let files = bundle["files"].as_object().cloned().unwrap_or_default();
            for (bundled, text) in &files {
                let golden = BUNDLED
                    .iter()
                    .find(|(path, _)| path == bundled)
                    .map(|(_, golden)| dir.join(golden));
                let text = text.as_str().unwrap_or_default();
                let matches = if bundled == &file {
                    text.as_bytes() == bytes
                } else {
                    golden.is_some_and(|golden| {
                        bless() || fs::read_to_string(golden).is_ok_and(|g| g == text)
                    })
                };
                if !matches {
                    failures.push(format!(
                        "{name}: generated {bundled} differs from its export golden"
                    ));
                }
            }
            bundle["files"] = files.keys().cloned().map(Value::from).collect();
            let mut text = serde_json::to_string_pretty(&bundle).expect("bundle serializes");
            text.push('\n');
            text
        });
        failures.extend(check_result(&name, &dir, "generate.json", &result));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
