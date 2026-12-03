use crate::crosswalk;
use crate::writer::{CffListItem, CffStep, edit_cff_sequence, splice_cff_scalar};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use unicode_normalization::UnicodeNormalization;
use yaml_edit::{Document, Scalar};

pub(crate) struct Author {
    given: Option<String>,
    family: String,
    id: Option<String>,
    has_family_parts: bool,
    #[cfg(not(target_arch = "wasm32"))]
    imported_entity: bool,
}

impl Author {
    pub(crate) fn new(
        given: Option<String>,
        family: Option<String>,
        id: Option<String>,
    ) -> Result<Self, String> {
        if given.as_ref().is_some_and(|text| {
            text.chars()
                .any(|ch| ch.is_control() && !ch.is_whitespace())
        }) {
            return Err("author given name contains a control character".into());
        }
        let given = given.as_deref().and_then(clean);
        let family = family
            .as_deref()
            .and_then(clean)
            .ok_or("expected an explicit author family name")?;
        Ok(Self {
            given,
            family,
            id,
            has_family_parts: false,
            #[cfg(not(target_arch = "wasm32"))]
            imported_entity: false,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn with_entity_kind(mut self, is_entity: bool) -> Self {
        self.imported_entity = is_entity;
        self
    }

    fn name_key(&self) -> (String, String) {
        (
            self.given.as_deref().unwrap_or_default().to_lowercase(),
            self.family.to_lowercase(),
        )
    }

    pub(crate) fn plain_name(&self) -> String {
        if self.family.is_empty() {
            return self.given.clone().unwrap_or_default();
        }
        self.given.as_ref().map_or_else(
            || self.family.clone(),
            |given| format!("{given} {}", self.family),
        )
    }

    pub(crate) fn shown(&self) -> String {
        let name = self.plain_name();
        self.id
            .as_ref()
            .map_or_else(|| name.clone(), |id| format!("{name} ({id})"))
    }
}

pub(super) fn given_only(given: Option<String>, id: Option<String>) -> Result<Author, String> {
    let given = given
        .as_deref()
        .and_then(clean)
        .ok_or("expected an author name")?;
    Ok(Author {
        given: Some(given),
        family: String::new(),
        id,
        has_family_parts: false,
        #[cfg(not(target_arch = "wasm32"))]
        imported_entity: false,
    })
}

fn clean(text: &str) -> Option<String> {
    let value = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!value.is_empty() && !value.chars().any(char::is_control)).then_some(value)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn manifest_author(raw: &str, format: &str) -> Option<Author> {
    let raw = raw.trim();
    let mut name = raw;
    if format != "composer"
        && let Some(index) = raw.find(['<', '('])
    {
        let mut suffix = &raw[index..];
        if let Some(email) = suffix.strip_prefix('<')
            && let Some((_, rest)) = email.split_once('>')
        {
            suffix = rest.trim_start();
        }
        if suffix.is_empty()
            || suffix
                .strip_prefix('(')
                .and_then(|url| url.strip_suffix(')'))
                .is_some_and(|url| !url.contains(')'))
        {
            name = &raw[..index];
        }
    }
    Author::new(None, Some(name.into()), None).ok()
}

#[cfg(not(target_arch = "wasm32"))]
fn name_key(text: &str) -> String {
    text.nfc().flat_map(char::to_lowercase).collect()
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn manifest_names_agree(
    left: &[Author],
    right: &[Author],
    (left_manifest, right_manifest): (bool, bool),
    one_author: bool,
) -> bool {
    let left = if one_author {
        &left[..left.len().min(1)]
    } else {
        left
    };
    let right = if one_author {
        &right[..right.len().min(1)]
    } else {
        right
    };
    if left.len() != right.len() {
        return false;
    }
    left.iter().zip(right).all(|(a, b)| {
        let (whole, parts) = if left_manifest { (a, b) } else { (b, a) };
        let name = name_key(&whole.family);
        let family = name_key(&parts.family);
        if left_manifest && right_manifest {
            return name == family;
        }
        let Some(given) = parts.given.as_deref().map(name_key) else {
            return name == family;
        };
        name == format!("{given} {family}")
            || name == format!("{family} {given}")
            || name == format!("{family}{given}")
            || name.split_once(',').is_some_and(|(first, rest)| {
                first.trim_end() == family && rest.trim_start() == given
            })
    })
}

/// Compare imports that can hold either a whole name or citation-style parts.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn imported_names_agree(left: &[Author], right: &[Author], one_author: bool) -> bool {
    let count = |authors: &[Author]| {
        if one_author {
            authors.len().min(1)
        } else {
            authors.len()
        }
    };
    count(left) == count(right)
        && left.iter().zip(right).take(count(left)).all(|(a, b)| {
            if conflicting_ids(a, b) {
                return false;
            }
            match (&a.given, &b.given) {
                (Some(a_given), Some(b_given)) => {
                    name_key(a_given) == name_key(b_given)
                        && name_key(&a.family) == name_key(&b.family)
                }
                (None, None) => name_key(&a.family) == name_key(&b.family),
                _ if a.imported_entity || b.imported_entity => false,
                _ if a.family.is_empty() || b.family.is_empty() => {
                    name_key(&a.plain_name()) == name_key(&b.plain_name())
                }
                _ => manifest_names_agree(
                    std::slice::from_ref(a),
                    std::slice::from_ref(b),
                    (a.given.is_none(), b.given.is_none()),
                    false,
                ),
            }
        })
}

#[derive(Clone, Copy)]
pub(crate) struct AuthorSlots {
    pub(crate) list: &'static str,
    pub(crate) given: &'static str,
    pub(crate) family: &'static str,
    pub(crate) id: &'static str,
    pub(crate) kind: Option<&'static str>,
    full_name: Option<&'static str>,
}

pub(crate) fn supports_author_format(format: &str) -> bool {
    matches!(format, "codemeta" | "cff-1.2.0")
}

impl AuthorSlots {
    pub(crate) fn load(format: &str) -> Result<Self, String> {
        if !supports_author_format(format) {
            return Err(
                "native author sync currently supports CodeMeta and CFF person lists".into(),
            );
        }
        let path = crosswalk::path(format, "author")?;
        let list = path
            .strip_suffix("[]")
            .filter(|root| simple_key(root))
            .ok_or("expected an author sequence at a single mapped key")?;
        let leaf = |term| {
            crosswalk::path(format, term)?
                .strip_prefix(path)
                .and_then(|path| path.strip_prefix('.'))
                .filter(|key| simple_key(key))
                .ok_or_else(|| format!("{format}: unsupported author mapping path for {term}"))
        };
        Ok(Self {
            list,
            given: leaf("author.givenName")?,
            family: leaf("author.familyName")?,
            id: leaf("author.@id")?,
            kind: (format == "codemeta")
                .then(|| leaf("author.resourceType"))
                .transpose()?,
            full_name: (format == "codemeta")
                .then(|| leaf("author.name"))
                .transpose()?,
        })
    }

    pub(crate) fn read_json(self, doc: &Value, first_only: bool) -> Result<Vec<Author>, String> {
        self.json_people(doc, first_only, false)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn compare_json(self, doc: &Value) -> Result<Vec<Author>, String> {
        self.json_people(doc, false, true)
    }

    fn json_people(
        self,
        doc: &Value,
        first_only: bool,
        comparison: bool,
    ) -> Result<Vec<Author>, String> {
        let node = doc.get(self.list).ok_or("expected a mapped author")?;
        let list = node
            .as_array()
            .map(Vec::as_slice)
            .or_else(|| {
                ((first_only || comparison) && node.is_object()).then(|| std::slice::from_ref(node))
            })
            .filter(|list| !list.is_empty())
            .ok_or("expected a nonempty mapped author array")?;
        let tag = self.kind.ok_or("expected a mapped author type")?;
        list.iter()
            .take(if first_only { 1 } else { usize::MAX })
            .map(|author| {
                let author = author.as_object().ok_or("expected an author mapping")?;
                let kind = author
                    .get(tag)
                    .or_else(|| author.get("type"))
                    .and_then(Value::as_str);
                let name =
                    |field: &str| author.get(field).and_then(Value::as_str).map(str::to_owned);
                let id = author
                    .get(self.id)
                    .and_then(crate::orcid)
                    .or_else(|| author.get("id").and_then(crate::orcid));
                let (given, family) = (name(self.given), name(self.family));
                if (first_only || comparison)
                    && matches!(kind, None | Some("Person" | "Organization"))
                    && given.is_none()
                    && family.is_none()
                    && let Some(full) = self.full_name.and_then(name)
                {
                    let person = Author::new(None, Some(full), id)?;
                    #[cfg(not(target_arch = "wasm32"))]
                    let person =
                        person.with_entity_kind(comparison && kind == Some("Organization"));
                    return Ok(person);
                }
                if !matches!(kind, None | Some("Person")) {
                    return Err(
                        "native author sync requires person entries, not roles or organizations"
                            .into(),
                    );
                }
                if comparison
                    && family
                        .as_deref()
                        .is_none_or(|value| value.trim().is_empty())
                {
                    return given_only(given, id);
                }
                Author::new(given, family, id)
            })
            .collect()
    }

    pub(crate) fn read_cff(self, doc: &Document, first_only: bool) -> Result<Vec<Author>, String> {
        let list = doc
            .get_sequence(self.list)
            .filter(|list| !list.is_empty())
            .ok_or("expected a nonempty mapped author sequence")?;
        list.values()
            .take(if first_only { 1 } else { usize::MAX })
            .map(|author| {
                let person = author.as_mapping().ok_or("expected an author mapping")?;
                let held = |field: &str| {
                    person.get(field).and_then(|value| {
                        value
                            .as_scalar()
                            .filter(|value| !value.is_null())
                            .map(Scalar::as_string)
                    })
                };
                let id = held(self.id)
                    .map(|id| crate::orcid(&Value::String(id)).ok_or("invalid author ORCID"))
                    .transpose()?;
                // CFF stores optional particles and suffixes separately, but they are part of the family name.
                let parts = held("name-particle");
                let suffix = held("name-suffix");
                let family = [
                    parts.as_deref(),
                    held(self.family).as_deref(),
                    suffix.as_deref(),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
                if held(self.family).and_then(|value| clean(&value)).is_none() {
                    return Err("expected an explicit author family name".into());
                }
                let mut author = Author::new(held(self.given), Some(family), id)?;
                author.has_family_parts = parts.is_some() || suffix.is_some();
                Ok(author)
            })
            .collect()
    }
}

fn simple_key(key: &str) -> bool {
    !key.is_empty() && !key.contains(['.', ' ', '[', ']'])
}

pub(crate) fn agree(source: &[Author], target: &[Author]) -> bool {
    source.len() == target.len()
        && source.iter().zip(target).all(|(author, existing)| {
            author.name_key() == existing.name_key() && !conflicting_ids(author, existing)
        })
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn matching_names_have_different_orcids(left: &[Author], right: &[Author]) -> bool {
    left.iter().zip(right).any(|(a, b)| {
        let key = |person: &Author| {
            (
                person.given.as_deref().map(name_key),
                name_key(&person.family),
            )
        };
        key(a) == key(b) && conflicting_ids(a, b)
    })
}

fn conflicting_ids(author: &Author, existing: &Author) -> bool {
    author
        .id
        .as_ref()
        .zip(existing.id.as_ref())
        .is_some_and(|(a, b)| a != b)
}

pub(crate) enum AuthorEdit {
    Existing {
        index: usize,
        given: Option<Option<String>>,
        family: Option<String>,
    },
    Insert(Author),
}

pub(crate) fn plan(source: Vec<Author>, target: &[Author]) -> Result<Vec<AuthorEdit>, String> {
    let mut target_ids = HashMap::new();
    for (index, person) in target.iter().enumerate() {
        if let Some(id) = &person.id
            && target_ids.insert(id.as_str(), index).is_some()
        {
            return Err("ambiguous author identity: the target has a duplicate ORCID".into());
        }
    }
    let mut ids = HashSet::new();
    let mut used = vec![false; target.len()];
    let mut matches = Vec::new();
    // Reserve identity matches before names so a homonym cannot take a known person's record.
    for person in &source {
        let mut matched = None;
        if let Some(id) = &person.id {
            if !ids.insert(id.as_str()) {
                return Err("ambiguous author identity: the source has a duplicate ORCID".into());
            }
            if let Some(&index) = target_ids.get(id.as_str()) {
                used[index] = true;
                matched = Some(index);
            }
        }
        matches.push(matched);
    }

    let mut source_names = HashMap::new();
    for person in source
        .iter()
        .zip(&matches)
        .filter_map(|(person, found)| found.is_none().then_some(person))
    {
        *source_names.entry(person.name_key()).or_insert(0_u32) += 1;
    }
    let mut target_names: HashMap<_, Vec<_>> = HashMap::new();
    let mut all_target_names = HashSet::new();
    for (index, person) in target.iter().enumerate() {
        let key = person.name_key();
        all_target_names.insert(key.clone());
        if !used[index] {
            target_names.entry(key).or_default().push(index);
        }
    }
    let mut inserted_names = HashMap::new();
    for (person, matched) in source.iter().zip(&mut matches) {
        if matched.is_some() {
            continue;
        }
        let key = person.name_key();
        if let Some(candidates) = target_names.remove(&key) {
            let [index] = candidates.as_slice() else {
                return Err(
                    "ambiguous author identity: the target has multiple matching names".into(),
                );
            };
            if source_names.get(&key) != Some(&1) {
                return Err(
                    "ambiguous author identity: the source has multiple matching names".into(),
                );
            }
            if conflicting_ids(person, &target[*index]) {
                return Err("matching author names have conflicting ORCIDs".into());
            }
            used[*index] = true;
            *matched = Some(*index);
        } else {
            let has_id = person.id.is_some();
            let previous = inserted_names.insert(key.clone(), has_id);
            if (!has_id && all_target_names.contains(&key))
                || previous.is_some_and(|other_has_id| !other_has_id || !has_id)
            {
                return Err(
                    "ambiguous author identity: the source has multiple matching names".into(),
                );
            }
        }
    }
    if used.contains(&false) {
        return Err("native author sync will not remove existing author records".into());
    }
    Ok(source
        .into_iter()
        .zip(matches)
        .map(|(person, matched)| {
            let Some(index) = matched else {
                return AuthorEdit::Insert(person);
            };
            let existing = &target[index];
            let (source_given, source_family) = person.name_key();
            let (target_given, target_family) = existing.name_key();
            AuthorEdit::Existing {
                index,
                given: (source_given != target_given).then_some(person.given),
                family: (source_family != target_family).then_some(person.family),
            }
        })
        .collect())
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn plan_same_position_renames(
    source: Vec<Author>,
    target: &[Author],
) -> Option<Vec<AuthorEdit>> {
    if source.len() != target.len()
        || source.iter().zip(target).any(|(author, previous)| {
            author.name_key() != previous.name_key()
                && (author.id.is_none() || author.id != previous.id)
        })
    {
        return None;
    }
    let edits = plan(source, target).ok()?;
    // Even an unambiguous identity match must not move a CFF author's comments.
    edits.iter().enumerate().all(|(position, edit)| {
        matches!(edit, AuthorEdit::Existing { index, .. } if *index == position)
    }).then_some(edits)
}

pub(crate) fn apply_json(
    doc: &mut Value,
    slots: AuthorSlots,
    edits: Vec<AuthorEdit>,
) -> Result<(), String> {
    let array = doc
        .get_mut(slots.list)
        .and_then(Value::as_array_mut)
        .ok_or("the JSON author array disappeared")?;
    let mut existing = std::mem::take(array)
        .into_iter()
        .map(Some)
        .collect::<Vec<_>>();
    for edit in edits {
        let value = match edit {
            AuthorEdit::Existing {
                index,
                given,
                family,
            } => {
                let mut author = existing
                    .get_mut(index)
                    .and_then(Option::take)
                    .ok_or("invalid author index")?;
                let record = author.as_object_mut().ok_or("expected an author mapping")?;
                if let Some(given) = given {
                    if let Some(value) = given {
                        record.insert(slots.given.into(), value.into());
                    } else {
                        record.shift_remove(slots.given);
                    }
                }
                if let Some(value) = family {
                    record.insert(slots.family.into(), value.into());
                }
                author
            }
            AuthorEdit::Insert(author) => {
                let mut record = Map::new();
                let tag = slots.kind.ok_or("expected a mapped CodeMeta author type")?;
                record.insert(tag.into(), "Person".into());
                let fields = author_fields(slots, author);
                record.extend(
                    fields
                        .into_iter()
                        .map(|(key, value)| (key.into(), value.into())),
                );
                Value::Object(record)
            }
        };
        array.push(value);
    }
    Ok(())
}

pub(crate) struct YamlAuthorEdit {
    list: &'static str,
    order: Vec<CffListItem>,
    fields: Vec<(usize, &'static str, String)>,
}

impl YamlAuthorEdit {
    pub(crate) fn new(
        slots: AuthorSlots,
        target: &[Author],
        edits: Vec<AuthorEdit>,
    ) -> Result<Self, String> {
        let mut order = Vec::new();
        let mut fields = Vec::new();
        for edit in edits {
            order.push(match edit {
                AuthorEdit::Existing { index, given, family } => {
                    let person = target.get(index).ok_or("invalid author index")?;
                    if let Some(given) = given {
                        let given = given.filter(|_| person.given.is_some())
                            .ok_or("native CFF sync will not create or remove a name field on an existing author")?;
                        fields.push((index, slots.given, given));
                    }
                    if let Some(family) = family {
                        if person.has_family_parts {
                            return Err("native CFF sync will not replace a family name with a particle or suffix".into());
                        }
                        fields.push((index, slots.family, family));
                    }
                    CffListItem::Existing(index)
                }
                AuthorEdit::Insert(author) => CffListItem::Insert(author_fields(slots, author)),
            });
        }
        Ok(Self {
            list: slots.list,
            order,
            fields,
        })
    }

    pub(crate) fn render(self, mut text: String) -> Result<String, String> {
        for (index, field, value) in self.fields {
            let path = [
                CffStep::Key(self.list),
                CffStep::Index(index),
                CffStep::Key(field),
            ];
            text = splice_cff_scalar(&text, &path, &value).map_err(|error| error.to_string())?;
        }
        if self
            .order
            .iter()
            .enumerate()
            .any(|(i, item)| !matches!(item, CffListItem::Existing(i_) if i == *i_))
        {
            return edit_cff_sequence(&text, &[CffStep::Key(self.list)], &self.order)
                .map_err(|error| error.to_string());
        }
        Ok(text)
    }
}

fn author_fields(slots: AuthorSlots, author: Author) -> Vec<(&'static str, String)> {
    let mut fields = Vec::new();
    if let Some(given) = author.given {
        fields.push((slots.given, given));
    }
    fields.push((slots.family, author.family));
    if let Some(id) = author.id {
        fields.push((slots.id, format!("https://orcid.org/{id}")));
    }
    fields
}
