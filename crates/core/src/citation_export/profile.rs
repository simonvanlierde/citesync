use regex::Regex;
use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock};

const PROFILE: &str = include_str!("../../../../src/citesync/bibliography-write-1.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Profile {
    schema_version: u32,
    pub(super) bibtex: Bibtex,
    pub(super) ris: Ris,
    #[serde(skip)]
    range: Option<Regex>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Bibtex {
    pub(super) slots: BibtexSlots,
    pub(super) container_title: Container,
    pub(super) arxiv_preprint: Arxiv,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BibtexSlots {
    pub(super) volume: String,
    pub(super) issue: String,
    pub(super) pagination: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Container {
    conference: String,
    default: String,
}

impl Container {
    pub(super) fn selected(&self, conference: bool) -> &String {
        if conference {
            &self.conference
        } else {
            &self.default
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Arxiv {
    pub(super) slots: ArxivSlots,
    #[serde(deserialize_with = "fixed_value")]
    pub(super) fixed: Fixed,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ArxivSlots {
    pub(super) arxiv_id: String,
    pub(super) primary_category: String,
}

pub(super) struct Fixed {
    pub(super) name: String,
    pub(super) value: String,
}

fn fixed_value<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Fixed, D::Error> {
    let values = BTreeMap::<String, String>::deserialize(d)?;
    if values.len() == 1
        && let Some((name, value)) = values.into_iter().next()
        && !value.is_empty()
    {
        return Ok(Fixed { name, value });
    }
    Err(serde::de::Error::custom("expected one fixed arXiv slot"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Ris {
    pub(super) slots: RisSlots,
    pub(super) container_title: Container,
    pub(super) pagination: Pagination,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RisSlots {
    pub(super) volume: String,
    pub(super) issue: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pagination {
    pub(super) start: String,
    pub(super) end: String,
    range_pattern: String,
}

impl Profile {
    fn load(raw: &str) -> Result<Self, String> {
        let mut profile: Self = serde_json::from_str(raw).map_err(|error| error.to_string())?;
        if profile.schema_version != 1 {
            return Err("unsupported bibliography write profile".into());
        }
        let bib = &profile.bibtex;
        let bib_slots = [
            &bib.slots.volume,
            &bib.slots.issue,
            &bib.slots.pagination,
            &bib.container_title.conference,
            &bib.container_title.default,
            &bib.arxiv_preprint.slots.arxiv_id,
            &bib.arxiv_preprint.slots.primary_category,
            &bib.arxiv_preprint.fixed.name,
        ];
        let ris = &profile.ris;
        let ris_slots = [
            &ris.slots.volume,
            &ris.slots.issue,
            &ris.container_title.conference,
            &ris.container_title.default,
            &ris.pagination.start,
            &ris.pagination.end,
        ];
        let distinct = |slots: &[&String]| {
            slots
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == slots.len()
        };
        if !distinct(&bib_slots)
            || !distinct(&ris_slots)
            || bib_slots.iter().any(|slot| {
                slot.is_empty() || !slot.bytes().all(|byte| byte.is_ascii_alphanumeric())
            })
            || ris_slots.iter().any(|slot| {
                slot.len() != 2
                    || !slot.starts_with(|ch: char| ch.is_ascii_uppercase())
                    || !slot
                        .bytes()
                        .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
            })
        {
            return Err("invalid or duplicate slot in bibliography write profile".into());
        }
        let range = Regex::new(&format!(r"\A(?:{})\z", ris.pagination.range_pattern))
            .map_err(|error| error.to_string())?;
        if range.captures_len() != 3 {
            return Err("RIS pagination needs start and end captures".into());
        }
        profile.range = Some(range);
        Ok(profile)
    }

    pub(super) fn page_range<'a>(&self, raw: &'a str) -> (&'a str, &'a str) {
        if let Some(matches) = self.range.as_ref().and_then(|range| range.captures(raw))
            && let (Some(start), Some(end)) = (matches.get(1), matches.get(2))
        {
            return (start.as_str(), end.as_str());
        }
        (raw, "")
    }

    pub(super) fn bibtex_pages(&self, raw: &str) -> String {
        let (start, end) = self.page_range(raw);
        if end.is_empty() {
            start.to_owned()
        } else {
            format!("{start}--{end}")
        }
    }
}

pub(super) fn profile() -> Result<&'static Profile, String> {
    static PIN: LazyLock<Result<Profile, String>> = LazyLock::new(|| Profile::load(PROFILE));
    PIN.as_ref().map_err(Clone::clone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_schema_and_every_render_slot() {
        assert!(
            Profile::load(&PROFILE.replace("\"schema_version\": 1", "\"schema_version\": 2"))
                .is_err()
        );
        assert!(Profile::load(&PROFILE.replace("\"number\"", "\"\"")).is_err());
        assert!(Profile::load(&PROFILE.replace("\"primaryCategory\"", "\"category\"")).is_err());
        assert!(Profile::load(&PROFILE.replace("\"EP\"", "\"SP\"")).is_err());
        assert!(profile().is_ok());
    }
}
