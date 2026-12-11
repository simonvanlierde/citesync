use crate::{
    capture::{Capture, mapping, new_directory},
    emit, hosted, terminal_diff,
};
use citesync_core::CiteStep;
use clap::Args;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(super) enum Query {
    Doi(String),
    Arxiv(String),
    Github(String),
    OpenAlex(String),
}

impl Query {
    fn parse(value: &str) -> Result<Self, String> {
        match citesync_core::citation_identifier(value) {
            Some(("doi", id)) => Ok(Self::Doi(id)),
            Some(("arxiv", id)) => Ok(Self::Arxiv(id)),
            Some(("github", id)) => Ok(Self::Github(id)),
            Some(("openalex", id)) => Ok(Self::OpenAlex(id)),
            _ => Err(
                "use a DOI, arXiv ID or URL, public GitHub repository URL, or OpenAlex work ID"
                    .into(),
            ),
        }
    }

    fn fields(&self) -> (&'static str, &str) {
        match self {
            Self::Doi(id) => ("doi", id),
            Self::Arxiv(id) => ("arxiv", id),
            Self::Github(id) => ("github", id),
            Self::OpenAlex(id) => ("openalex", id),
        }
    }
}

fn evidence_id(value: &str) -> Result<String, String> {
    citesync_core::openalex_id(value)
        .map(str::to_owned)
        .ok_or_else(|| "use an OpenAlex work ID such as W1234 or https://openalex.org/W1234".into())
}

#[derive(Args)]
#[command(after_help = "Example: citesync cite 10.7717/peerj.4375 --replay capture.json --json")]
pub(super) struct Citation {
    /// DOI, arXiv ID, public GitHub repository URL, or OpenAlex work ID.
    #[arg(value_parser = Query::parse)]
    identifier: Query,
    #[arg(long, default_value = "bibtex", value_parser = ["bibtex", "ris", "csl-json", "cff", "codemeta"])]
    format: String,
    /// Cite the repository's preferred citation instead of the repository itself.
    #[arg(long)]
    preferred: bool,
    /// Include evidence for a matching OpenAlex work in JSON.
    #[arg(long, value_name = "WORK", value_parser = evidence_id)]
    openalex: Option<String>,
    /// Replay a saved JSON file or a capture directory without the network.
    #[arg(long, value_name = "PATH", conflicts_with_all = ["capture", "save_responses"])]
    replay: Option<PathBuf>,
    /// Save a portable capture in the JSON report.
    #[arg(long, conflicts_with = "save_responses")]
    capture: bool,
    /// Save provider responses and the capture manifest to a new directory.
    #[arg(long, value_name = "DIR")]
    save_responses: Option<PathBuf>,
}

impl Citation {
    pub(super) fn validate(&self, json: bool) -> Result<(), String> {
        if self.capture && !json {
            return Err("--capture requires --json".into());
        }
        if self.openalex.is_some() && !json {
            return Err("--openalex requires --json to include its evidence".into());
        }
        if self.preferred && !matches!(self.identifier, Query::Github(_)) {
            return Err("--preferred requires a GitHub repository URL".into());
        }
        if let Some(path) = &self.replay
            && std::fs::symlink_metadata(path)
                .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
        {
            return Err(format!("not a capture file or directory: {path:?}"));
        }
        if let Some(destination) = &self.save_responses {
            new_directory(destination)?;
        }
        Ok(())
    }

    pub(super) fn run(self, out: &mut impl Write, json: bool) -> Result<u8, String> {
        let report = if let Some(path) = &self.replay {
            self.replay(path)?
        } else {
            self.online()?
        };
        if json {
            emit(out, &report)?;
        } else {
            let text = report["citation"]["text"]
                .as_str()
                .ok_or("missing citation text")?;
            out.write_all(text.as_bytes())
                .map_err(|error| error.to_string())?;
            if let Some(notes) = report["notes"].as_array() {
                let mut err = io::stderr().lock();
                for note in notes.iter().filter_map(Value::as_str) {
                    let _ = writeln!(err, "{}", terminal_diff(note));
                }
            }
        }
        Ok(0)
    }

    /// The identifier as the API and the citation request take it.
    fn identifier_text(&self) -> String {
        match &self.identifier {
            Query::Github(id) => format!("https://github.com/{id}"),
            query => query.fields().1.to_owned(),
        }
    }

    fn online(&self) -> Result<Value, String> {
        let mut payload = json!({
            "identifier": self.identifier_text(),
            "format": self.format,
            "preferred": self.preferred,
            "capture": self.capture || self.save_responses.is_some(),
        });
        if let Some(openalex) = &self.openalex {
            payload["openalex"] = json!(openalex);
        }
        let mut report = hosted::cite(&payload)?;
        if let Some(destination) = &self.save_responses {
            let bundle = report
                .as_object_mut()
                .and_then(|fields| fields.remove("capture"))
                .ok_or("the CiteSync API did not return a citation capture")?;
            Capture::save_bundle(bundle, destination)?;
        }
        Ok(report)
    }

    fn replay(&self, path: &Path) -> Result<Value, String> {
        let held = Capture::load(path)?;
        let mut request = citesync_core::CiteRequest::new(
            &self.identifier_text(),
            &self.format,
            self.preferred,
            self.openalex.as_deref(),
        )?;
        // A capture holds every response, so only an optional one it lacks needs another step.
        let mut absent = HashSet::new();
        let mut report = loop {
            let step = request.step(env!("CARGO_PKG_VERSION"), |url| {
                if absent.contains(url) {
                    Some(None)
                } else {
                    held.get(url).ok()
                }
            })?;
            match step {
                CiteStep::Done(report) => break report,
                CiteStep::Fetch {
                    url,
                    optional: true,
                    ..
                } => {
                    absent.insert(url);
                }
                CiteStep::Fetch { url, .. } => {
                    held.get(&url)?;
                    return Err(format!("citation capture lacks a response for {url}"));
                }
            }
        };
        report["provenance"] =
            serde_json::to_value(held.manifest).map_err(|error| error.to_string())?;
        report["provenance"]["mapping"] = mapping();
        report["errors"] = json!([]);
        Ok(report)
    }
}
