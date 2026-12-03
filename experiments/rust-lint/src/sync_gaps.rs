use super::{
    Author, Document, Keywords, author_disagreement, filename, format, manifest, mismatch_rule,
    normalize, people, preview_repr, same_scalar, scalar_disagreement,
};
use crate::{Report, config::Config, crosswalk, finding};

/// These comparisons run independently of the writer and never supply a replacement value.
pub const GAP_TERMS: &[&str] = &[
    "name",
    "version",
    "author",
    "license",
    "codeRepository",
    "description",
    "keywords",
    "datePublished",
];

/// Compare the other holders of a term when the configured source has no value.
/// Observe files in metadata order, so the first disagreement names the same
/// earlier file as the reference check.
pub struct GapCheck<'a> {
    terms: Vec<Term<'a>>,
    keywords: Keywords,
}

struct Term<'a> {
    name: &'static str,
    rule: &'static str,
    holders: Vec<(&'a str, Held)>,
}

enum Held {
    Scalar(String),
    Authors(Vec<Author>),
    Keywords(Vec<String>),
}

impl<'a> GapCheck<'a> {
    pub fn new(source_path: &str, source_text: &str, config: &Config) -> Option<Self> {
        let name = filename(source_path);
        let source = Document::parse(name, source_text).ok()?;
        let terms = GAP_TERMS
            .iter()
            .copied()
            .filter_map(|term| {
                let rule = mismatch_rule(term).ok()?;
                if term == "author" && manifest(name) {
                    // A manifest may have a source author that this reader cannot compare.
                    return None;
                }
                let compare = (term == "keywords" && manifest(name))
                    || matches!(read(&source, name, term), Ok(None));
                compare.then_some(Term {
                    name: term,
                    rule,
                    holders: Vec::new(),
                })
            })
            .collect::<Vec<_>>();
        (!terms.is_empty()).then_some(Self {
            terms,
            keywords: Keywords {
                case_sensitive: config.keywords_case_sensitive,
                ignore_separators: config.keywords_ignore_separators,
            },
        })
    }

    pub fn observe(&mut self, path: &'a str, text: &str) -> Report<'a> {
        let mut report = Report {
            file: path,
            findings: Vec::new(),
        };
        let name = filename(path);
        let Ok(document) = Document::parse(name, text) else {
            return report;
        };
        for term in &mut self.terms {
            let Ok(Some(value)) = read(&document, name, term.name) else {
                continue;
            };
            // Python retains just the first finding for the same file, term and rule.
            if let Some((rule, message)) = term.holders.iter().find_map(|(reference, earlier)| {
                compare(term, reference, earlier, path, &value, &self.keywords)
            }) {
                report
                    .findings
                    .push(finding(path, Some(term.name.into()), rule, message));
            }
            term.holders.push((path, value));
        }
        report
    }
}

fn compare(
    term: &Term<'_>,
    reference: &str,
    earlier: &Held,
    target: &str,
    value: &Held,
    keywords: &Keywords,
) -> Option<(&'static str, String)> {
    match (earlier, value) {
        (Held::Scalar(a), Held::Scalar(b)) if !same_scalar(term.name, a, b) => {
            Some((term.rule, scalar_disagreement(reference, a, b)))
        }
        (Held::Authors(a), Held::Authors(b)) if !people::agree(a, b) => {
            Some((term.rule, author_disagreement(reference, a, b)))
        }
        (Held::Keywords(a), Held::Keywords(b)) => {
            let source = filename(reference);
            let name = filename(target);
            let manifests = (manifest(source), manifest(name));
            let rule = if manifests.0 || manifests.1 {
                "keywords-not-subset"
            } else {
                term.rule
            };
            let key = Keywords {
                case_sensitive: keywords.case_sensitive,
                ignore_separators: keywords.ignore_separators
                    || [source, name].contains(&"Cargo.toml"),
            };
            key.compare(a, b, (reference, target), manifests, preview_repr)
                .map(|message| (rule, message))
        }
        _ => None,
    }
}

fn read(document: &Document, name: &str, term: &str) -> Result<Option<Held>, String> {
    if manifest(name) && matches!(term, "name" | "description" | "datePublished" | "author") {
        return Ok(None);
    }
    let kind = format(name);
    let Ok(path) = crosswalk::path(kind, term) else {
        return Ok(None);
    };
    if term == "keywords" {
        return document
            .keywords(kind)
            .map(|values| values.map(Held::Keywords));
    }
    if term == "author" {
        if !document.has_authors(kind) {
            return Ok(None);
        }
        return document
            .authors(kind)
            .map(|(_, values)| (!values.is_empty()).then_some(Held::Authors(values)));
    }
    let raw = if term == "codeRepository" {
        document
            .repository(kind)?
            .map(|(_, text)| super::fields::repository_decode(&text, kind))
    } else {
        document.scalar(path)?.map(|(_, text)| text)
    };
    let Some(raw) = raw.filter(|text| !text.trim().is_empty()) else {
        return Ok(None);
    };
    let text = normalize(term, &raw)?;
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err("unsupported comparison value".into());
    }
    Ok(Some(Held::Scalar(text)))
}
