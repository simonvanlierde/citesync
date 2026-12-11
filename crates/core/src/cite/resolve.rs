//! Which provider responses a citation needs, and the report they make, without network access.
//! The CLI replays a capture and the Worker fetches: each answers [`Step::Fetch`] in its own way.

use super::{arxiv_record_id, cite, cite_arxiv, openalex};
use crate::ids::{arxiv_parts, citation_identifier, openalex_id};
use serde_json::{Value, json};

const CROSSREF: &str = "https://api.crossref.org/works/";
const DATACITE: &str = "https://api.datacite.org/dois/";
const OPENALEX: &str = "https://api.openalex.org/works/";
const ARXIV: &str = "https://export.arxiv.org/api/query?id_list=";
pub const CITE_FORMATS: &[&str] = &["bibtex", "ris", "csl-json", "cff", "codemeta"];

/// One citation lookup, checked.
pub struct CiteRequest {
    provider: &'static str,
    value: String,
    format: String,
    preferred: bool,
    openalex: Option<String>,
    // The work's report, once its responses are held: OpenAlex evidence steps reuse it.
    rendered: Option<Value>,
}

/// The next response a lookup needs, or its report. `optional` marks a response the citation
/// does without when the provider fails or the capture lacks it: answer it as not found.
#[derive(Debug, PartialEq)]
pub enum Step {
    Fetch {
        provider: &'static str,
        url: String,
        optional: bool,
    },
    Done(Value),
}

enum Halt {
    Need(Step),
    Error(String),
}

impl From<String> for Halt {
    fn from(error: String) -> Self {
        Self::Error(error)
    }
}

impl From<&str> for Halt {
    fn from(error: &str) -> Self {
        Self::Error(error.into())
    }
}

impl CiteRequest {
    pub fn new(
        identifier: &str,
        format: &str,
        preferred: bool,
        openalex: Option<&str>,
    ) -> Result<Self, String> {
        let (provider, value) = citation_identifier(identifier).ok_or(
            "use a DOI, an arXiv ID or URL, a public GitHub repository URL, or an OpenAlex work ID",
        )?;
        if !CITE_FORMATS.contains(&format) {
            return Err(format!(
                "choose a citation format: {}",
                CITE_FORMATS.join(", ")
            ));
        }
        if preferred && provider != "github" {
            return Err("preferred requires a GitHub repository URL".into());
        }
        let openalex = openalex
            .map(|raw| {
                openalex_id(raw)
                    .map(str::to_owned)
                    .ok_or("use an OpenAlex work ID such as W1234 or https://openalex.org/W1234")
            })
            .transpose()?;
        Ok(Self {
            provider,
            value,
            format: format.into(),
            preferred,
            openalex,
            rendered: None,
        })
    }

    fn input(&self) -> Value {
        json!({"provider": self.provider, "value": self.value})
    }

    /// Run the lookup over the responses held so far. `held(url)` is `None` for a URL not fetched
    /// yet and `Some(None)` for one the provider has no record of. Calling again after each new
    /// response repeats the earlier steps, which only read held responses.
    pub fn step<'a>(
        &mut self,
        version: &str,
        held: impl Fn(&str) -> Option<Option<&'a [u8]>>,
    ) -> Result<Step, String> {
        match self.run(version, &held) {
            Ok(report) => Ok(Step::Done(report)),
            Err(Halt::Need(step)) => Ok(step),
            Err(Halt::Error(error)) => Err(error),
        }
    }

    fn run<'a>(
        &mut self,
        version: &str,
        held: &impl Fn(&str) -> Option<Option<&'a [u8]>>,
    ) -> Result<Value, Halt> {
        let report = match &self.rendered {
            Some(report) => report,
            None => {
                let report = self.render(held)?;
                self.rendered.insert(report)
            }
        };
        let mut evidence = None;
        if let Some(evidence_id) = &self.openalex {
            let record = openalex::openalex_work(evidence_id, work(held, evidence_id, "")?)?;
            let references = work(held, evidence_id, "/references")?;
            let selected = if self.preferred {
                &report["work"]["preferred"]
            } else {
                &report["work"]
            };
            evidence = Some(openalex::openalex_evidence(
                evidence_id,
                &record,
                references,
                selected,
            )?);
        }
        let mut report = self.rendered.take().unwrap_or_default();
        let mut envelope = json!({
            "schema_version": 1,
            "tool": {"name": "citesync", "version": version},
            "input": self.input(),
        });
        if let (Some(envelope), Some(fields)) = (envelope.as_object_mut(), report.as_object_mut()) {
            envelope.append(fields);
            envelope.insert(
                "selected".into(),
                (if self.preferred { "preferred" } else { "main" }).into(),
            );
            if let Some(evidence) = evidence {
                envelope.insert("openalex".into(), evidence);
            }
        }
        Ok(envelope)
    }

    /// The work's own report, before the envelope and OpenAlex evidence.
    fn render<'a>(&self, held: &impl Fn(&str) -> Option<Option<&'a [u8]>>) -> Result<Value, Halt> {
        let get = |provider, url, optional| need(held, provider, url, optional);
        let (provider, id) = if self.provider == "openalex" {
            let record = openalex::openalex_work(&self.value, work(held, &self.value, "")?)?;
            openalex::openalex_target(&record)?.ok_or_else(|| {
                format!(
                    "OpenAlex {}: no DOI or arXiv identifier to resolve",
                    self.value
                )
            })?
        } else {
            (self.provider, self.value.clone())
        };
        let format = self.format.as_str();
        Ok(match provider {
            "doi" => {
                let query = quote(&id);
                let crossref = format!("{CROSSREF}{query}");
                if let Some(bytes) = get("crossref", crossref.clone(), false)? {
                    cite("crossref", &id, &crossref, bytes, format)?
                } else {
                    let datacite = format!("{DATACITE}{query}");
                    let bytes = get("datacite", datacite.clone(), false)?
                        .ok_or_else(|| format!("DOI '{id}': no record at Crossref or DataCite"))?;
                    cite("datacite", &id, &datacite, bytes, format)?
                }
            }
            "arxiv" => {
                let source = format!("{ARXIV}{}", quote(&id));
                let atom = get("arxiv", source.clone(), false)?.ok_or("no record at arxiv")?;
                let canonical = arxiv_record_id(&id, atom)?;
                let (unversioned, _) = arxiv_parts(&canonical);
                let names = format!(
                    "{DATACITE}{}",
                    quote(&format!("10.48550/arXiv.{unversioned}"))
                );
                let names = get("datacite", names, true)?;
                cite_arxiv(&id, &source, atom, format, |_| names)?
            }
            _ => self.github(&id, &get)?,
        })
    }

    fn github<'a>(
        &self,
        id: &str,
        get: &impl Fn(&'static str, String, bool) -> Result<Option<&'a [u8]>, Halt>,
    ) -> Result<Value, Halt> {
        let repo = format!("https://github.com/{id}");
        let commits = format!("https://api.github.com/repos/{id}/commits?per_page=1");
        let history = get("github", commits.clone(), false)?.ok_or("no record at github")?;
        let history: Value = serde_json::from_slice(history)
            .map_err(|_| format!("{commits}: invalid JSON metadata"))?;
        let rev = history
            .pointer("/0/sha")
            .and_then(Value::as_str)
            .filter(|rev| {
                rev.len() == 40
                    && rev
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
            })
            .ok_or_else(|| {
                format!("{repo}: GitHub did not return a commit for the default branch")
            })?;
        let provider = if self.preferred {
            "github-preferred"
        } else {
            "github"
        };
        for file in ["CITATION.cff", "codemeta.json"] {
            let source = format!("https://raw.githubusercontent.com/{id}/{rev}/{file}");
            if let Some(bytes) = get("github", source.clone(), false)? {
                return Ok(cite(provider, id, &source, bytes, &self.format)?);
            }
        }
        Err(format!("{repo} at {rev}: no root CITATION.cff or codemeta.json").into())
    }
}

/// A held response, or the step that fetches it.
fn need<'a>(
    held: &impl Fn(&str) -> Option<Option<&'a [u8]>>,
    provider: &'static str,
    url: String,
    optional: bool,
) -> Result<Option<&'a [u8]>, Halt> {
    match held(&url) {
        Some(bytes) => Ok(bytes),
        None => Err(Halt::Need(Step::Fetch {
            provider,
            url,
            optional,
        })),
    }
}

/// An OpenAlex work, or its references with `suffix` `/references`.
fn work<'a>(
    held: &impl Fn(&str) -> Option<Option<&'a [u8]>>,
    id: &str,
    suffix: &str,
) -> Result<&'a [u8], Halt> {
    Ok(
        need(held, "openalex", format!("{OPENALEX}{id}{suffix}"), false)?
            .ok_or("no record at openalex")?,
    )
}

/// Percent-encode all but the URL-unreserved characters, as one path or query segment.
fn quote(text: &str) -> String {
    let mut escaped = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            escaped.push(char::from(byte));
        } else {
            escaped.push_str(&format!("%{byte:02X}"));
        }
    }
    escaped
}
