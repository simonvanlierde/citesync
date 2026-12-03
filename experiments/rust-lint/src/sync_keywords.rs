use std::collections::{HashMap, HashSet};
use unicode_normalization::UnicodeNormalization;

pub(super) fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) struct Keywords {
    pub case_sensitive: bool,
    pub ignore_separators: bool,
}

pub(super) enum Edit {
    Keep(usize),
    Replace(usize, String),
    Append(String),
}

impl Keywords {
    fn key(&self, value: &str, spaced: bool) -> String {
        let value = if spaced || self.ignore_separators {
            clean(&value.replace(['-', '_'], " "))
        } else {
            clean(value)
        };
        if self.case_sensitive {
            value
        } else {
            value.nfc().collect::<String>().to_lowercase()
        }
    }

    fn near<'a>(&self, source: &'a [String]) -> HashMap<String, &'a str> {
        let mut spaced = HashMap::new();
        for word in source {
            spaced.entry(self.key(word, true)).or_insert(word.as_str());
        }
        spaced
    }

    pub(super) fn compare(
        &self,
        source: &[String],
        target: &[String],
        paths: (&str, &str),
        manifests: (bool, bool),
        quote: impl Fn(&str) -> String,
    ) -> Option<String> {
        let (source_path, target_path) = paths;
        match manifests {
            (true, true) => None,
            (false, false) => {
                let a: HashSet<_> = source.iter().map(|word| self.key(word, false)).collect();
                let b: HashSet<_> = target.iter().map(|word| self.key(word, false)).collect();
                let near = self.near(source);
                let mut from = HashSet::new();
                let mut to = HashSet::new();
                let pairs = target
                    .iter()
                    .filter_map(|word| {
                        let close = *near.get(&self.key(word, true))?;
                        if b.contains(&self.key(close, false)) || !from.insert(word.as_str()) {
                            return None;
                        }
                        to.insert(close);
                        Some(format!(
                            "{} differs from {} only in separators",
                            quote(word),
                            quote(close)
                        ))
                    })
                    .collect::<Vec<_>>();
                let missing = source
                    .iter()
                    .filter(|word| {
                        !to.contains(word.as_str()) && !b.contains(&self.key(word, false))
                    })
                    .map(String::as_str)
                    .collect::<Vec<_>>();
                let extra = target
                    .iter()
                    .filter(|word| {
                        !from.contains(word.as_str()) && !a.contains(&self.key(word, false))
                    })
                    .map(String::as_str)
                    .collect::<Vec<_>>();
                let mut details = Vec::new();
                if !missing.is_empty() {
                    details.push(format!("missing {}", missing.join(", ")));
                }
                if !extra.is_empty() {
                    details.push(format!("extra {}", extra.join(", ")));
                }
                details.extend(pairs);
                (!details.is_empty())
                    .then(|| format!("{} (compared with {source_path})", details.join("; ")))
            }
            (source_manifest, _) => {
                let (manifest, citation, manifest_path, citation_path) = if source_manifest {
                    (source, target, source_path, target_path)
                } else {
                    (target, source, target_path, source_path)
                };
                let known: HashSet<_> = citation.iter().map(|word| self.key(word, false)).collect();
                let near = self.near(citation);
                let extra = manifest
                    .iter()
                    .filter(|word| !known.contains(&self.key(word, false)))
                    .map(|word| match near.get(&self.key(word, true)) {
                        Some(close) => format!(
                            "{word} ({citation_path} has {}: differs only in separators)",
                            quote(close)
                        ),
                        None => word.clone(),
                    })
                    .collect::<Vec<_>>();
                (!extra.is_empty()).then(|| {
                    format!(
                        "{}: in {manifest_path}, not in {citation_path}",
                        extra.join(", ")
                    )
                })
            }
        }
    }

    pub(super) fn edits(
        &self,
        source: &[String],
        target: &[String],
        add: bool,
        remove: bool,
    ) -> Vec<Edit> {
        let want: HashSet<_> = source.iter().map(|word| self.key(word, false)).collect();
        let near = self.near(source);
        let mut counts = HashMap::new();
        for word in target {
            *counts.entry(self.key(word, false)).or_insert(0_usize) += 1;
        }
        let mut have = HashSet::new();
        let mut plan = Vec::new();
        for (index, word) in target.iter().enumerate() {
            let key = self.key(word, false);
            let near = near.get(&self.key(word, true)).and_then(|word| {
                let close = self.key(word, false);
                (!counts.contains_key(&close)).then_some((word, close))
            });
            if let Some((close, new_key)) = near {
                if let Some(count) = counts.get_mut(&key) {
                    *count -= 1;
                    if *count == 0 {
                        counts.remove(&key);
                    }
                }
                counts.insert(new_key.clone(), 1);
                have.insert(new_key);
                plan.push(Edit::Replace(index, (*close).into()));
            } else if !remove || want.contains(&key) {
                have.insert(key);
                plan.push(Edit::Keep(index));
            }
        }
        if add {
            plan.extend(
                source
                    .iter()
                    .filter(|word| !have.contains(&self.key(word, false)))
                    .cloned()
                    .map(Edit::Append),
            );
        }
        plan
    }
}
