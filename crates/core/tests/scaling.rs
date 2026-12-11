//! Lint work must grow linearly with the number of authors. Allocations stand in for work:
//! the YAML tree and its cursors allocate per node, and a count does not change with host load.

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
