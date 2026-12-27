use super::{Budget, Finding, Map, Value, Vocabulary, finding, items, ld};
use crate::Rule;
use indexmap::IndexMap;
use std::collections::{BTreeSet, HashMap, HashSet, hash_map::RandomState};
use std::hash::BuildHasher;

#[expect(
    clippy::too_many_arguments,
    reason = "one caller, and each is a fact about its document"
)]
pub(super) fn check<'a>(
    file: &'a str,
    data: &Map<String, Value>,
    vocabulary: &'static Vocabulary<'static>,
    version: &str,
    inline: &HashSet<&str>,
    foreign: bool,
    schema: bool,
    budget: &mut Budget,
) -> Vec<Finding<'a>> {
    let mut walk = Walk {
        file,
        vocabulary,
        version,
        inline,
        schema,
        found: IndexMap::new(),
        left: budget.left,
        omitted: HashMap::new(),
        hasher: RandomState::new(),
    };
    walk.object(data, "", foreign);
    budget.left = walk.left;
    budget.omitted.extend(walk.omitted.values());
    walk.found.into_values().collect()
}

struct Walk<'a, 'b> {
    file: &'a str,
    vocabulary: &'static Vocabulary<'static>,
    version: &'b str,
    inline: &'b HashSet<&'b str>,
    schema: bool,
    found: IndexMap<String, Finding<'a>>,
    left: usize,
    /// Findings past the budget by path hash: enough to count each path once.
    omitted: HashMap<u64, Rule>,
    hasher: RandomState,
}

impl Walk<'_, '_> {
    /// Report a path once, with the message built only for a finding that is kept.
    fn add(&mut self, path: String, rule: Rule, message: impl FnOnce() -> String) {
        let repeat = |first| !(first == Rule::TextNotObject && rule == Rule::WrongType);
        let first = self.found.get(&path).map(|first| first.rule);
        if first.is_some_and(repeat) {
            return;
        }
        if first.is_none() && self.left == 0 {
            let first = self
                .omitted
                .entry(self.hasher.hash_one(&path))
                .or_insert(rule);
            if !repeat(*first) {
                *first = rule;
            }
            return;
        }
        let finding = finding(self.file, Some(path.clone()), rule, message());
        self.left = self.left.saturating_sub(finding.size());
        self.found.insert(path, finding);
    }

    fn walk(&mut self, node: &Value, path: &str, foreign: bool) {
        match node {
            Value::Array(values) => {
                for value in values {
                    self.walk(value, path, foreign);
                }
            }
            Value::Object(object) => self.object(object, path, foreign),
            _ => {}
        }
    }

    fn object(&mut self, node: &Map<String, Value>, path: &str, foreign: bool) {
        if !path.is_empty() && types(node).any(|kind| !self.vocabulary.context_types.contains(kind))
        {
            return;
        }
        let foreign = foreign || (!path.is_empty() && node.contains_key("@context"));
        for (key, value) in node {
            if matches!(key.as_str(), "@context" | "@type" | "@id" | "type" | "id") {
                continue;
            }
            if key.starts_with('@') {
                self.walk(value, path, foreign);
                continue;
            }
            let term = key.strip_prefix("codemeta:").unwrap_or(key);
            let custom = foreign || self.inline.contains(key.as_str());
            if self.vocabulary.context_terms.contains(term) {
                if !custom
                    && let Some(range) = self.vocabulary.term_ranges.get(term)
                    && let Some((rule, message)) =
                        off_range(value, range, self.vocabulary, self.version)
                {
                    self.add(format!("{path}{key}"), rule, || message);
                }
                if value.is_object() || value.is_array() {
                    self.walk(value, &format!("{path}{key}."), foreign);
                }
            } else if !key.starts_with("schema:") {
                let (vocabulary, version, schema) = (self.vocabulary, self.version, self.schema);
                let foreign = custom || term.contains(':') && term == key;
                let rule = if foreign || schema {
                    Rule::ForeignTerm
                } else {
                    Rule::UnknownTerm
                };
                self.add(format!("{path}{key}"), rule, || {
                    let message = format!("not a CodeMeta {version} term");
                    if foreign {
                        return format!("{message}; from another context");
                    }
                    let hint = [("3.1", false), ("4.0", true)]
                        .into_iter()
                        .map(|(version, four)| (version, crate::crosswalk::vocabulary(four)))
                        .find(|(_, vocabulary)| vocabulary.context_terms.contains(term))
                        .map_or_else(
                            || {
                                suggestion(term, &vocabulary.context_terms)
                                    .map_or_else(String::new, |term| {
                                        format!("; did you mean '{term}'?")
                                    })
                            },
                            |(version, _)| format!("; CodeMeta {version} has it"),
                        );
                    if schema {
                        format!("{message}; resolves under @vocab (schema.org){hint}")
                    } else {
                        format!("{message}{hint}")
                    }
                });
            }
        }
    }
}

fn types(node: &Map<String, Value>) -> impl Iterator<Item = &str> {
    ld(node, "type")
        .into_iter()
        .flat_map(items)
        .filter_map(Value::as_str)
}

fn datatype(kind: &str) -> bool {
    matches!(
        kind,
        "Text" | "URL" | "Date" | "DateTime" | "Time" | "Number" | "Integer" | "Float" | "Boolean"
    )
}

fn off_range(
    value: &Value,
    range: &[&str],
    vocabulary: &Vocabulary<'_>,
    version: &str,
) -> Option<(Rule, String)> {
    let (last, rest) = range.split_last()?;
    let expects = || {
        if rest.is_empty() {
            format!("CodeMeta {version} expects {last}")
        } else {
            format!("CodeMeta {version} expects {} or {last}", rest.join(", "))
        }
    };
    let has_text = range.iter().any(|kind| datatype(kind));
    let only_datatypes = range.iter().all(|kind| datatype(kind));
    let mut warning = false;
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        let value = match value {
            Value::Array(values) => {
                pending.extend(values.iter().rev());
                continue;
            }
            Value::Object(node) => {
                if let Some(inner) = node.get("@list").or_else(|| node.get("@set")) {
                    pending.push(inner);
                    continue;
                }
                node.get("@value").unwrap_or(value)
            }
            _ => value,
        };
        let wrong = match value {
            Value::String(_) => {
                warning |= !has_text;
                continue;
            }
            Value::Bool(_) if !range.iter().any(|kind| matches!(*kind, "Boolean" | "Text")) => {
                "a boolean".into()
            }
            Value::Number(_)
                if !range
                    .iter()
                    .any(|kind| matches!(*kind, "Number" | "Integer" | "Float" | "Text")) =>
            {
                "a number".into()
            }
            Value::Object(object) if !only_datatypes => {
                let named: BTreeSet<_> = types(object)
                    .map(|kind| kind.strip_prefix("schema:").unwrap_or(kind))
                    .collect();
                if named.is_empty()
                    || named.iter().any(|kind| {
                        *kind == "Role"
                            || kind.contains(':')
                            || !vocabulary.class_parents.contains_key(kind)
                            || fits(kind, range, vocabulary)
                    })
                {
                    continue;
                }
                named.into_iter().collect::<Vec<_>>().join(" and ")
            }
            _ => continue,
        };
        return Some((Rule::WrongType, format!("{wrong}, {}", expects())));
    }
    warning.then(|| (Rule::TextNotObject, format!("text, {}", expects())))
}

fn fits(kind: &str, range: &[&str], vocabulary: &Vocabulary<'_>) -> bool {
    range.contains(&kind)
        || vocabulary
            .class_parents
            .get(kind)
            .is_some_and(|parents| parents.iter().any(|parent| fits(parent, range, vocabulary)))
}

fn suggestion<'a>(word: &str, terms: &HashSet<&'a str>) -> Option<&'a str> {
    // difflib.get_close_matches uses matching blocks, a 0.6 cutoff, then the
    // lexicographically greatest candidate on a tie.
    let word: Vec<_> = word.chars().collect();
    let mut letters = [0_usize; 128];
    for &ch in &word {
        if let Some(count) = letters.get_mut(ch as usize) {
            *count += 1;
        }
    }
    terms
        .iter()
        .filter_map(|&candidate| {
            let len = candidate.chars().count();
            let total = len + word.len();
            if 10 * len.min(word.len()) < 3 * total {
                return None;
            }
            // Matching blocks hold no more letters than the two words share in any order.
            let mut left = letters;
            let shared = candidate.chars().filter(|&ch| {
                left.get_mut(ch as usize).is_none_or(|count| {
                    let found = *count > 0;
                    *count -= usize::from(found);
                    found
                })
            });
            if 10 * shared.count() < 3 * total {
                return None;
            }
            let chars: Vec<_> = candidate.chars().collect();
            let equal = matching(&chars, &word);
            (10 * equal >= 3 * total).then_some((2.0 * equal as f64 / total as f64, candidate))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)))
        .map(|(_, term)| term)
}

pub(super) fn matching(a: &[char], b: &[char]) -> usize {
    let mut longest = (0, 0, 0);
    let mut previous = vec![0; b.len() + 1];
    let mut row = previous.clone();
    for (i, left) in a.iter().enumerate() {
        for (j, right) in b.iter().enumerate() {
            let len = if left == right { previous[j] + 1 } else { 0 };
            row[j + 1] = len;
            if len > longest.2 {
                longest = (i + 1 - len, j + 1 - len, len);
            }
        }
        std::mem::swap(&mut previous, &mut row);
    }
    let (i, j, len) = longest;
    if len == 0 {
        0
    } else {
        len + matching(&a[..i], &b[..j]) + matching(&a[i + len..], &b[j + len..])
    }
}
