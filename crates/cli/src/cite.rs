use crate::{
    capture::{Capture, mapping, new_directory},
    emit, hosted, terminal_diff,
};
use clap::Args;
use serde_json::{Value, json};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const CROSSREF: &str = "https://api.crossref.org/works/";
const DATACITE: &str = "https://api.datacite.org/dois/";
const OPENALEX: &str = "https://api.openalex.org/works/";
const ARXIV: &str = "https://export.arxiv.org/api/query?id_list=";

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

    fn online(&self) -> Result<Value, String> {
        let (provider, id) = self.identifier.fields();
        let identifier = if provider == "github" {
            format!("https://github.com/{id}")
        } else {
            id.to_owned()
        };
        let mut payload = json!({
            "identifier": identifier,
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
        let (provider, value) = self.identifier.fields();
        let openalex = |id: &str| {
            let url = format!("{OPENALEX}{id}");
            let bytes = held.get(&url)?.ok_or("no record at openalex")?;
            citesync_core::openalex_work(id, bytes)
        };
        let resolved = if let Query::OpenAlex(id) = &self.identifier {
            match citesync_core::openalex_target(&openalex(id)?)? {
                Some(("doi", doi)) => Query::Doi(doi),
                Some(("arxiv", arxiv)) => Query::Arxiv(arxiv),
                _ => {
                    return Err(format!(
                        "OpenAlex {id}: no DOI or arXiv identifier to resolve"
                    ));
                }
            }
        } else {
            self.identifier.clone()
        };
        let mut report = match &resolved {
            Query::Doi(id) => self.doi(&held, id),
            Query::Arxiv(id) => self.arxiv(&held, id),
            Query::Github(id) => self.github(&held, id),
            Query::OpenAlex(_) => Err("OpenAlex did not resolve to a citation identifier".into()),
        }?;
        if let Some(id) = &self.openalex {
            let work = openalex(id)?;
            let url = format!("{OPENALEX}{id}/references");
            let references = held.get(&url)?.ok_or("no record at openalex")?;
            let selected = if self.preferred {
                &report["work"]["preferred"]
            } else {
                &report["work"]
            };
            report["openalex"] = citesync_core::openalex_evidence(id, &work, references, selected)?;
        }
        report["schema_version"] = json!(1);
        report["tool"] = json!({"name": "citesync", "version": env!("CARGO_PKG_VERSION")});
        report["input"] = json!({"provider": provider, "value": value});
        report["selected"] = json!(if self.preferred { "preferred" } else { "main" });
        report["provenance"] =
            serde_json::to_value(held.manifest).map_err(|error| error.to_string())?;
        report["provenance"]["mapping"] = mapping();
        report["errors"] = json!([]);
        Ok(report)
    }

    fn doi(&self, held: &Capture, id: &str) -> Result<Value, String> {
        let query = hosted::quote(id);
        let source = format!("{CROSSREF}{query}");
        if let Some(bytes) = held.get(&source)? {
            return citesync_core::hosted_cite("crossref", id, &source, bytes, &self.format);
        }
        let source = format!("{DATACITE}{query}");
        let bytes = held
            .get(&source)?
            .ok_or("no record at Crossref or DataCite")?;
        citesync_core::hosted_cite("datacite", id, &source, bytes, &self.format)
    }

    fn arxiv(&self, held: &Capture, id: &str) -> Result<Value, String> {
        let source = format!("{ARXIV}{}", hosted::quote(id));
        let bytes = held.get(&source)?.ok_or("no record at arxiv")?;
        citesync_core::hosted_cite_arxiv(id, &source, bytes, &self.format, |canonical| {
            let (unversioned, _) = citesync_core::arxiv_parts(canonical);
            let extra = format!(
                "{DATACITE}{}",
                hosted::quote(&format!("10.48550/arXiv.{unversioned}"))
            );
            held.get(&extra).ok().flatten()
        })
    }

    fn github(&self, held: &Capture, id: &str) -> Result<Value, String> {
        let commits = format!("https://api.github.com/repos/{id}/commits?per_page=1");
        let bytes = held.get(&commits)?.ok_or("no record at github")?;
        let history: Value =
            serde_json::from_slice(bytes).map_err(|_| "invalid GitHub commit list")?;
        let rev = history
            .pointer("/0/sha")
            .and_then(Value::as_str)
            .filter(|value| {
                value.len() == 40
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
            })
            .ok_or("GitHub did not return a commit for the default branch")?;
        let prefix = format!("https://raw.githubusercontent.com/{id}/{rev}");
        let provider = if self.preferred {
            "github-preferred"
        } else {
            "github"
        };
        for file in ["CITATION.cff", "codemeta.json"] {
            let source = format!("{prefix}/{file}");
            if let Some(bytes) = held.get(&source)? {
                return citesync_core::hosted_cite(provider, id, &source, bytes, &self.format);
            }
        }
        Err("no root CITATION.cff or codemeta.json".into())
    }
}
