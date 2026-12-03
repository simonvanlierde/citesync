use super::{
    Author, Document, Keywords, author_disagreement, filename, format, manifest, mismatch_rule,
    normalize, people, preview_repr, same_scalar, scalar_disagreement,
};
use crate::{Report, config::Config, crosswalk, finding};
use std::path::Path;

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
    source_authors: Option<SourceAuthors<'a>>,
    holders: Vec<(&'a str, Held)>,
}

struct SourceAuthors<'a> {
    path: &'a str,
    authors: Vec<Author>,
    orcid_slot: bool,
}

enum Held {
    Scalar(String),
    Authors(Vec<Author>),
    Keywords(Vec<String>),
}

impl<'a> GapCheck<'a> {
    pub fn new(
        root: &Path,
        source_path: &'a str,
        source_text: &str,
        config: &Config,
    ) -> Option<Self> {
        let name = filename(source_path);
        let source = Document::parse_at(name, source_text, Some((root, source_path))).ok();
        let terms = GAP_TERMS
            .iter()
            .copied()
            .filter_map(|term| {
                let rule = mismatch_rule(term).ok()?;
                let source_authors = match source
                    .as_ref()
                    .map_or(Ok(None), |source| read(source, name, term))
                {
                    Ok(Some(Held::Authors(authors))) => Some(SourceAuthors {
                        path: source_path,
                        authors,
                        orcid_slot: crosswalk::path(format(name), "author.@id").is_ok(),
                    }),
                    Ok(None) => None,
                    _ if term == "keywords" && manifest(name) => None,
                    _ => return None,
                };
                Some(Term {
                    name: term,
                    rule,
                    source_authors,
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

    pub fn observe(&mut self, root: &Path, path: &'a str, text: &str, dataset: bool) -> Report<'a> {
        let mut report = Report {
            file: path,
            findings: Vec::new(),
        };
        let name = if dataset {
            "dataset.codemeta.json"
        } else {
            filename(path)
        };
        let Ok(document) = Document::parse_at(name, text, Some((root, path))) else {
            return report;
        };
        for term in &mut self.terms {
            if dataset && term.name == "license" {
                // Dataset licences compare only against the source or its configured override.
                continue;
            }
            let Ok(Some(value)) = read(&document, name, term.name) else {
                continue;
            };
            // Python retains just the first finding for the same file, term and rule.
            let mismatch =
                if let (Some(source), Held::Authors(authors)) = (&term.source_authors, &value) {
                    source_author_mismatch(source, name, authors, &term.holders)
                        .map(|message| (term.rule, message))
                } else {
                    term.holders.iter().find_map(|(reference, earlier)| {
                        compare(term, reference, earlier, path, name, &value, &self.keywords)
                    })
                };
            if let Some((rule, message)) = mismatch {
                report
                    .findings
                    .push(finding(path, Some(term.name.into()), rule, message));
            }
            term.holders.push((path, value));
        }
        report
    }
}

fn source_author_mismatch(
    source: &SourceAuthors<'_>,
    target: &str,
    authors: &[Author],
    holders: &[(&str, Held)],
) -> Option<String> {
    let source_name = filename(source.path);
    if (manifest(source_name) || manifest(target))
        && !author_lists_agree(source_name, &source.authors, target, authors)
    {
        return Some(author_disagreement(source.path, &source.authors, authors));
    }
    if source.orcid_slot || manifest(target) {
        return None;
    }
    holders.iter().find_map(|(path, prior)| {
        let Held::Authors(earlier) = prior else {
            return None;
        };
        people::matching_names_have_different_orcids(earlier, authors)
            .then(|| author_disagreement(path, earlier, authors))
    })
}

fn author_lists_agree(
    left_name: &str,
    left: &[Author],
    right_name: &str,
    right: &[Author],
) -> bool {
    let manifests = (manifest(left_name), manifest(right_name));
    let names = [left_name, right_name];
    let one_author = names
        .iter()
        .any(|name| matches!(format(name), "npm" | "quarto"));
    if names
        .iter()
        .any(|name| matches!(format(name), "julia" | "r-description"))
    {
        people::imported_names_agree(left, right, one_author)
    } else if manifests.0 || manifests.1 {
        people::manifest_names_agree(left, right, manifests, one_author)
    } else {
        people::agree(left, right)
    }
}

fn compare(
    term: &Term<'_>,
    reference: &str,
    earlier: &Held,
    target: &str,
    target_name: &str,
    value: &Held,
    keywords: &Keywords,
) -> Option<(&'static str, String)> {
    match (earlier, value) {
        (Held::Scalar(a), Held::Scalar(b)) if term.name == "license" => {
            (!super::licence_equivalent(a, b))
                .then(|| (term.rule, scalar_disagreement(reference, a, b)))
        }
        (Held::Scalar(a), Held::Scalar(b)) if !same_scalar(term.name, a, b) => {
            Some((term.rule, scalar_disagreement(reference, a, b)))
        }
        (Held::Authors(a), Held::Authors(b)) => {
            let agree = author_lists_agree(filename(reference), a, target_name, b);
            (!agree).then(|| (term.rule, author_disagreement(reference, a, b)))
        }
        (Held::Keywords(a), Held::Keywords(b)) => {
            let source = filename(reference);
            let name = target_name;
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
    if manifest(name) && matches!(term, "name" | "description" | "datePublished") {
        return Ok(None);
    }
    let kind = format(name);
    let Ok(path) = crosswalk::path(kind, term) else {
        return Ok(None);
    };
    if term == "license" {
        return document
            .comparison_licence(kind)
            .map(|value| value.map(Held::Scalar));
    }
    if term == "keywords" {
        return document
            .keywords(kind)
            .map(|values| values.map(Held::Keywords));
    }
    if term == "author" {
        if kind == "r-description"
            && let Document::Json(data) = document
        {
            let authors = crate::r_description::authors(data)?;
            return Ok((!authors.is_empty()).then_some(Held::Authors(authors)));
        }
        if kind == "julia"
            && let Document::Json(data) = document
        {
            let authors = crate::julia::authors(data);
            return Ok((!authors.is_empty()).then_some(Held::Authors(authors)));
        }
        if manifest(name) {
            return manifest_authors(document, kind, path);
        }
        if !document.has_authors(kind) {
            return Ok(None);
        }
        if kind == "codemeta"
            && let Document::Json(data) = document
        {
            return people::AuthorSlots::load(kind)?
                .compare_json(data)
                .map(|values| (!values.is_empty()).then_some(Held::Authors(values)));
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
        document
            .comparable_scalar(kind, path)?
            .map(|(_, text)| text)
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

fn manifest_authors(document: &Document, kind: &str, path: &str) -> Result<Option<Held>, String> {
    let leaf = super::manifest_author_leaf(kind, path)?;
    let names = match document {
        #[cfg(not(target_arch = "wasm32"))]
        Document::Manifest(manifest) => manifest.author_names(
            path.strip_suffix("[]")
                .ok_or("expected a manifest author array")?,
            leaf,
        )?,
        Document::Json(data) => crosswalk::resolve(data, path)?
            .into_iter()
            .map(|entry| {
                if kind == "npm" && entry.is_array() {
                    return Err("npm takes one author".into());
                }
                Ok(if entry.is_string() && (kind == "npm" || leaf.is_none()) {
                    entry.as_str()
                } else {
                    leaf.and_then(|key| crosswalk::scalar_at(entry, key))
                        .and_then(serde_json::Value::as_str)
                })
            })
            .collect::<Result<Vec<_>, String>>()?
            .into_iter()
            .flatten()
            .collect(),
        Document::Cff(..) => return Err("expected a package manifest".into()),
    };
    let authors: Vec<_> = names
        .into_iter()
        .filter_map(|raw| {
            if kind == "maven" {
                return crate::maven::literal(raw)
                    .then(|| Author::new(None, Some(raw.to_owned()), None).ok())
                    .flatten();
            }
            people::manifest_author(raw, kind)
        })
        .collect();
    Ok((!authors.is_empty()).then_some(Held::Authors(authors)))
}
