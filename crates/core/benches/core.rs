//! Wall-time benches of the hosted entry points: `just bench`. Inputs come from `fixtures`.

use base64::Engine as _;
use divan::black_box;

mod fixtures;

fn main() {
    divan::main();
}

#[divan::bench(args = [1, 40, 400])]
fn lint_cff(bencher: divan::Bencher, authors: usize) {
    let text = fixtures::cff(authors);
    bencher.bench(|| {
        citesync_core::validate(
            [(
                "CITATION.cff",
                Some("CITATION.cff"),
                black_box(text.as_bytes()),
            )],
            citesync_core::ReportFormat::Json,
            "bench",
        )
    });
}

#[divan::bench(args = [1, 400])]
fn lint_codemeta(bencher: divan::Bencher, authors: usize) {
    let text = fixtures::codemeta(authors);
    bencher.bench(|| {
        citesync_core::validate(
            [(
                "codemeta.json",
                Some("codemeta.json"),
                black_box(text.as_bytes()),
            )],
            citesync_core::ReportFormat::Json,
            "bench",
        )
    });
}

#[divan::bench(args = [(40, false), (400, false), (400, true)])]
fn generate_from_cff(bencher: divan::Bencher, (authors, archive): (usize, bool)) {
    let text = fixtures::cff(authors);
    bencher.bench(|| {
        citesync_core::generate(
            "CITATION.cff",
            black_box(text.as_bytes()),
            archive,
            &[],
            None,
        )
    });
}

#[divan::bench(args = [(40, false), (400, false), (400, true)])]
fn generate_from_codemeta(bencher: divan::Bencher, (authors, archive): (usize, bool)) {
    let text = fixtures::codemeta(authors);
    bencher.bench(|| {
        citesync_core::generate(
            "codemeta.json",
            black_box(text.as_bytes()),
            archive,
            &[],
            None,
        )
    });
}

/// Renders the Crossref response saved in the CLI's replay fixture, as `cite --replay` does.
#[divan::bench]
fn cite_replay(bencher: divan::Bencher) {
    let capture: serde_json::Value = serde_json::from_str(include_str!(
        "../../cli/tests/fixtures/citation-capture.json"
    ))
    .expect("the capture fixture is JSON");
    let response = capture["files"]["response-1.bin"]
        .as_str()
        .expect("a saved response");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(response)
        .expect("the saved response is base64");
    let source = capture["manifest"]["responses"][0]["url"]
        .as_str()
        .expect("a response URL");
    citesync_core::cite("crossref", "10.12345/Example", source, &bytes, "bibtex")
        .expect("the saved response renders");
    bencher.bench(|| {
        citesync_core::cite(
            "crossref",
            "10.12345/Example",
            source,
            black_box(&bytes),
            "bibtex",
        )
    });
}
