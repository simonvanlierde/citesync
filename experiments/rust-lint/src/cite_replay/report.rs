use super::{CROSSREF, Replay, doi_metadata, error, provider, quote};
use serde::Serialize;
use serde_json::{Value, json};
use std::io::{self, Write};
use std::path::Path;

pub(super) const FALLBACK: &str = "use the Python citesync command for citation reports outside offline DataCite dataset replay in CSL-JSON";

pub(super) fn run(source: &Path, doi: &str, out: &mut impl Write) -> io::Result<u8> {
    let replay = match Replay::load(source) {
        Ok(replay) => replay,
        Err(message) => return failed(out, &message),
    };
    if replay
        .get(&format!("{CROSSREF}{}", quote(doi)))
        .is_ok_and(|body| body.is_some())
    {
        return error(3, FALLBACK);
    }
    let (_, source, data) = match doi_metadata(
        &mut |url| replay.get(url).map(|body| body.map(<[u8]>::to_vec)),
        doi,
    ) {
        Ok(resolved) => resolved,
        Err(message) => return failed(out, &message),
    };
    if replay.responses.len() != 2 {
        return error(
            3,
            "use the Python citesync command for citation reports with additional captured responses",
        );
    }
    let (citation, record) = match provider::datacite_dataset_report(&source, &data, doi) {
        Ok(Some(report)) => report,
        Ok(None) => return error(3, FALLBACK),
        Err(message) => return failed(out, &message),
    };
    let pin = include_str!("../../../../src/citesync/MAPPING_SOURCE");
    let mapping: serde_json::Map<_, _> = pin
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(key, _)| matches!(*key, "tag" | "commit"))
        .map(|(key, value)| (key.into(), value.trim().into()))
        .collect();
    let responses: Vec<_> = replay.responses.values().map(|(row, _)| row).collect();
    write(
        out,
        json!({
            "input": { "provider": "doi", "value": doi },
            "work": {
                "kind": "dataset", "record": record, "source": source, "revision": null,
                "related": {}, "preferred": null, "preferred_issue": null, "attribution": [],
            },
            "selected": "main",
            "citation": { "format": "csl-json", "text": citation.text },
            "notes": citation.notes,
            "provenance": {
                "schema_version": 1,
                "mapping_sha256": replay.mapping_sha256,
                "responses": responses,
                "mapping": mapping,
            },
            "errors": [],
        }),
    )?;
    Ok(0)
}

fn failed(out: &mut impl Write, message: &str) -> io::Result<u8> {
    write(
        out,
        json!({ "errors": [{ "message": message, "help": null }] }),
    )?;
    Ok(3)
}

fn write(out: &mut impl Write, body: Value) -> io::Result<()> {
    #[derive(Serialize)]
    struct Envelope {
        schema_version: u64,
        tool: Value,
        #[serde(flatten)]
        body: Value,
    }
    serde_json::to_writer_pretty(
        &mut *out,
        &Envelope {
            schema_version: env!("CITESYNC_REPORT_SCHEMA").parse().unwrap_or(1),
            tool: json!({ "name": "citesync", "version": env!("CITESYNC_REFERENCE_VERSION") }),
            body,
        },
    )?;
    writeln!(out)?;
    out.flush()
}
