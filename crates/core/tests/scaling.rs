//! Lint work must grow linearly with the number of authors. Allocations stand in for work:
//! the YAML tree and its cursors allocate per node, each comparison of a key with a CodeMeta term
//! allocates its score rows, and a count does not change with host load.

#[path = "../benches/fixtures/mod.rs"]
mod fixtures;

fn lint_allocations(text: &str, filename: &str) -> u64 {
    let lint = || {
        citesync_core::validate(
            [(filename, Some(filename), text.as_bytes())],
            citesync_core::ReportFormat::Json,
            "test",
        )
    };
    // The first call loads the embedded mappings once per process.
    let first = lint();
    assert_eq!(first["summary"]["errors"], 0, "{first}");
    allocation_counter::measure(|| {
        std::hint::black_box(lint());
    })
    .count_total
}

#[test]
fn lint_work_grows_linearly_with_authors() {
    for (filename, make) in [
        ("CITATION.cff", fixtures::cff as fn(usize) -> String),
        ("codemeta.json", fixtures::codemeta),
    ] {
        let small = lint_allocations(&make(40), filename);
        let large = lint_allocations(&make(400), filename);
        let ratio = large as f64 / small as f64;
        // Linear work gives about 10 and quadratic about 100.
        assert!(
            ratio < 15.0,
            "{filename}: 40 authors {small} allocations, 400 authors {large}, ratio {ratio:.1}"
        );
    }
}

/// Allocations to lint `extra` as further members of a small CodeMeta document, past those for
/// `base`, within `limit` bytes of findings.
fn extra_allocations(base: &str, extra: &str, limit: usize) -> allocation_counter::AllocationInfo {
    let measure = |members: &str| {
        let text = format!(r#"{{"@context":"https://w3id.org/codemeta/3.0"{members}}}"#);
        let lint = || {
            citesync_core::validate_within(
                [("codemeta.json", None, text.as_bytes())],
                citesync_core::ReportFormat::Json,
                "test",
                limit,
            )
        };
        lint();
        allocation_counter::measure(|| {
            std::hint::black_box(lint());
        })
    };
    let base = measure(base);
    let mut all = measure(extra);
    all.count_total -= base.count_total;
    all
}

#[test]
fn a_key_is_compared_with_the_vocabulary_once_per_path_and_only_with_likely_terms() {
    let people = |key: &str| {
        let person = format!(r#"{{"@type":"Person","givenName":"Josiah"{key}}}"#);
        format!(r#","author":[{}]"#, vec![person; 400].join(","))
    };
    let distinct: String = (0..400).map(|i| format!(r#","custom{i}":0"#)).collect();
    for (case, base, extra, limit, most) in [
        // Repeats of one path cost its key and path strings, not a comparison.
        (
            "repeated",
            people(""),
            people(r#","softwareRequirement":"x""#),
            usize::MAX,
            10,
        ),
        ("distinct", String::new(), distinct.clone(), usize::MAX, 150),
        ("past the limit", String::new(), distinct, 1, 10),
    ] {
        let each = extra_allocations(&base, &extra, limit).count_total / 400;
        assert!(each <= most, "{case}: {each} allocations per key");
    }
}

#[test]
fn a_report_limit_bounds_the_memory_of_repeated_key_paths() {
    let keys: Vec<_> = (0..9_000).map(|i| format!(r#""my{i}":0"#)).collect();
    let nested = format!(
        ",{}{}{}",
        r#""codemeta:softwareRequirements":{"#.repeat(100),
        keys.join(","),
        "}".repeat(100)
    );
    let peak = extra_allocations("", &nested, 200_000).bytes_max;
    assert!(peak < 10_000_000, "{peak} bytes");
}
