use super::{Person, Record};
use indexmap::IndexMap;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::LazyLock;

const NS: &str = "http://datacite.org/schema/kernel-4";
const SPDX: &str = "https://spdx.org/licenses/";
const PROFILE: &str = include_str!("../../../../src/citesync/datacite-xml-write-4.7.json");
// Top-level serialization order required by the DataCite XSD sequence.
const ORDER: &[&str] = &[
    "identifier",
    "creators",
    "titles",
    "publisher",
    "publicationYear",
    "resourceType",
    "subjects",
    "contributors",
    "dates",
    "relatedIdentifiers",
    "version",
    "rightsList",
    "descriptions",
];

#[derive(Deserialize)]
struct Profile {
    schema_version: u32,
    schema: String,
    slots: HashMap<String, Vec<Slot>>,
}

#[derive(Deserialize)]
struct Slot {
    element: String,
    #[serde(default)]
    fixed: IndexMap<String, String>,
    attribute: Option<String>,
    spdx: Option<Spdx>,
}

/// Where an SPDX licence goes, so the mapping export reads it back.
#[derive(Deserialize)]
struct Spdx {
    attribute: String,
    #[serde(default)]
    fixed: IndexMap<String, String>,
}

static XML: LazyLock<Result<Profile, String>> = LazyLock::new(|| {
    serde_json::from_str::<Profile>(PROFILE)
        .map_err(|error| error.to_string())
        .and_then(|profile| match profile.schema_version {
            1 => Ok(profile),
            version => Err(format!(
                "unsupported DataCite write profile schema_version {version}"
            )),
        })
});

impl Profile {
    fn slots(&self, term: &str) -> Result<&[Slot], String> {
        self.slots
            .get(term)
            .filter(|slots| !slots.is_empty())
            .map(Vec::as_slice)
            .ok_or_else(|| format!("DataCite XML has no mapped slot for {term}"))
    }

    fn put<'a>(&'a self, root: &mut Element<'a>, term: &str, value: &str) -> Result<(), String> {
        for slot in self.slots(term)? {
            root.add(slot).value(slot, value);
        }
        Ok(())
    }

    fn people<'a>(
        &'a self,
        root: &mut Element<'a>,
        term: &str,
        people: &[Person],
    ) -> Result<(), String> {
        let slot = self
            .slots(term)?
            .first()
            .ok_or("missing DataCite person slot")?;
        for person in people {
            let node = root.add(slot);
            if term == "contributor" {
                node.attr("contributorType", "Other");
            }
            let name = self
                .slots(&format!("{term}.name"))?
                .first()
                .ok_or("missing DataCite name slot")?;
            let display = node.add(name);
            display.attr(
                "nameType",
                if person.organization {
                    "Organizational"
                } else {
                    "Personal"
                },
            );
            let text =
                if !person.organization && !person.given.is_empty() && !person.family.is_empty() {
                    format!("{}, {}", person.family, person.given)
                } else {
                    person.name.clone()
                };
            display.value(name, &text);
            if !person.organization {
                for (field, part) in [("givenName", &person.given), ("familyName", &person.family)]
                {
                    if !part.is_empty() {
                        self.put(node, &format!("{term}.{field}"), part)?;
                    }
                }
            }
            if let Some(orcid) = &person.orcid {
                self.put(
                    node,
                    &format!("{term}.@id"),
                    &format!("https://orcid.org/{orcid}"),
                )?;
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Element<'a> {
    tag: &'a str,
    attrs: IndexMap<&'a str, String>,
    children: Vec<Element<'a>>,
    text: String,
}

impl<'a> Element<'a> {
    fn new(tag: &'a str) -> Self {
        Self {
            tag,
            ..Self::default()
        }
    }

    fn attr(&mut self, key: &'a str, value: &str) {
        self.attrs.insert(key, value.into());
    }

    fn push(&mut self, node: Self) -> &mut Self {
        self.children.push_mut(node)
    }

    fn add(&mut self, slot: &'a Slot) -> &mut Self {
        let mut parent = self;
        let mut elements = slot.element.split('/').peekable();
        while let Some(tag) = elements.next() {
            if elements.peek().is_none() {
                let leaf = parent.push(Self::new(tag));
                for (key, value) in &slot.fixed {
                    leaf.attr(key, value);
                }
                return leaf;
            }
            parent = if let Some(index) = parent.children.iter().position(|node| node.tag == tag) {
                &mut parent.children[index]
            } else {
                parent.push(Self::new(tag))
            };
        }
        parent
    }

    fn value(&mut self, slot: &'a Slot, value: &str) {
        if let Some(attribute) = &slot.attribute {
            self.attr(attribute, value);
        } else {
            self.text = value.into();
        }
    }

    fn write(&self, out: &mut String, depth: usize) {
        let indent = "  ".repeat(depth);
        let _ = write!(out, "{indent}<{}", self.tag);
        for (attr, value) in &self.attrs {
            let _ = write!(out, " {attr}=\"");
            escape(out, value, true);
            out.push('"');
        }
        if self.children.is_empty() && self.text.is_empty() {
            out.push_str(" />\n");
            return;
        }
        out.push('>');
        escape(out, &self.text, false);
        if !self.children.is_empty() {
            out.push('\n');
            for child in &self.children {
                child.write(out, depth + 1);
            }
            out.push_str(&indent);
        }
        let _ = writeln!(out, "</{}>", self.tag);
    }
}

/// XML 1.0 forbids these characters even when escaped.
fn xml_forbidden(ch: char) -> bool {
    matches!(ch, '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}')
}

pub(super) fn xml_text(value: &str) -> String {
    value
        .chars()
        .filter(|ch| !xml_forbidden(*ch))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn escape(out: &mut String, value: &str, attribute: bool) {
    for ch in value.chars().filter(|ch| !xml_forbidden(*ch)) {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
}

fn require(record: &Record) -> Result<&[u32], String> {
    let why = if record.doi.is_empty() {
        "no file gives a DOI: set `doi` in CITATION.cff or `identifier` in codemeta.json".into()
    } else if record.authors.is_empty() {
        "no file gives an author".into()
    } else if record.publisher.is_empty() {
        if record.publisher_unusable {
            "codemeta.json: publisher can't be used: give a name, or an Organization with a name"
                .into()
        } else {
            "no file gives a publisher: set `publisher` in codemeta.json".into()
        }
    } else if let Some(date) = &record.date {
        return Ok(date);
    } else if record.date_source.is_empty() {
        "no release year: set `date-released` in CITATION.cff or `datePublished` in codemeta.json"
            .into()
    } else {
        let date = &record.date_source;
        let shown = if date.contains('\'') {
            format!("{date:?}")
        } else {
            format!("'{}'", date.escape_debug())
        };
        format!(
            "codemeta.json: datePublished ({shown}) can't be used: write YYYY, YYYY-MM or YYYY-MM-DD"
        )
    };
    Err(format!("{why}, which DataCite requires"))
}

pub(super) fn render(record: &Record, dataset: bool) -> Result<String, String> {
    if dataset {
        return Err("datacite does not support citation kind 'dataset'".into());
    }
    let date = require(record)?;
    let profile = XML.as_ref().map_err(Clone::clone)?;
    let mut root = Element::new("resource");
    root.attr("xmlns", NS);
    root.attr("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance");
    root.attr("xsi:schemaLocation", &format!("{NS} {}", profile.schema));

    for (term, value) in [
        ("identifier", &record.doi),
        ("name", &record.title),
        ("publisher", &record.publisher),
        ("version", &record.version),
        ("description", &record.description),
        ("codeRepository", &record.repo),
    ] {
        if !value.is_empty() {
            profile.put(&mut root, term, &xml_text(value))?;
        }
    }
    profile.people(&mut root, "author", &record.authors)?;
    profile.people(&mut root, "contributor", &record.contributors)?;
    for slot in profile.slots("datePublished")? {
        let mut shown = date
            .first()
            .map_or_else(String::new, |year| format!("{year:04}"));
        if slot.element != "publicationYear" {
            for part in date.iter().skip(1) {
                let _ = write!(shown, "-{part:02}");
            }
        }
        root.add(slot).value(slot, &shown);
    }
    for slot in profile.slots("resourceType")? {
        let node = root.add(slot);
        node.value(slot, "Software");
        node.text = "Software".into();
    }
    let mut seen = HashSet::new();
    for keyword in record.keywords.iter().map(|keyword| xml_text(keyword)) {
        if !keyword.is_empty() && seen.insert(keyword.clone()) {
            profile.put(&mut root, "keywords", &keyword)?;
        }
    }
    if !record.license.is_empty() {
        let licence = &record.license;
        let lower = licence.to_ascii_lowercase();
        let spdx = !lower.starts_with("licenseref-")
            && lower != "proprietary"
            && licence
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || b".+-".contains(&ch));
        let url = licence
            .strip_prefix("https://")
            .or_else(|| licence.strip_prefix("http://"))
            .is_some_and(|tail| !tail.is_empty() && !tail.contains(char::is_whitespace));
        for slot in profile.slots("license")? {
            let node = root.add(slot);
            if let (true, Some(target)) = (spdx, &slot.spdx) {
                node.attr(&target.attribute, licence);
                for (key, value) in &target.fixed {
                    node.attr(key, value);
                }
                node.value(slot, &format!("{SPDX}{licence}.html"));
            } else if url {
                node.value(slot, licence);
            } else {
                node.text.clone_from(licence);
            }
        }
    }
    root.children
        .sort_by_key(|node| ORDER.iter().position(|tag| *tag == node.tag));
    let mut out = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n".to_string();
    root.write(&mut out, 0);
    Ok(out)
}
