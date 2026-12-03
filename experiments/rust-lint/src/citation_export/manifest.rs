use super::{Person, clean, doi, is_group_name, path, person_text, resolve, swhid};
use serde_json::Value;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub(crate) fn supported(format: &str) -> bool {
    matches!(
        format,
        "pep621"
            | "cargo"
            | "npm"
            | "typst"
            | "r-description"
            | "julia"
            | "pkg-info"
            | "composer"
            | "maven"
            | "quarto"
    )
}

pub(crate) fn adapt(data: &mut Value, format: &str) -> Result<(), String> {
    match format {
        "pep621" => {
            let Some(project) = data.get_mut("project").and_then(Value::as_object_mut) else {
                return Ok(());
            };
            if let Some(dynamic) = project.get("dynamic") {
                let dynamic = dynamic
                    .as_array()
                    .ok_or("PEP 621 dynamic must be a list")?
                    .iter()
                    .map(|field| {
                        field
                            .as_str()
                            .map(str::to_owned)
                            .ok_or("PEP 621 dynamic needs field names")
                    })
                    .collect::<Result<std::collections::HashSet<_>, _>>()?;
                project.retain(|key, _| !dynamic.contains(key.as_str()));
            }
            if let Some(urls) = project.get_mut("urls").and_then(Value::as_object_mut) {
                let aliases = urls
                    .iter()
                    .filter_map(|(label, value)| {
                        let key = crate::manifest_edit::pep621_label(label)?;
                        (!urls.contains_key(key)).then(|| (key, value.clone()))
                    })
                    .collect::<Vec<_>>();
                for (key, value) in aliases {
                    urls.entry(key).or_insert(value);
                }
            }
        }
        "cargo" => {
            let (table, _) = path(format, "name")?
                .split_once('.')
                .ok_or("expected a mapped Cargo package table")?;
            let inherited = data
                .get("workspace")
                .and_then(|workspace| workspace.get(table))
                .cloned();
            if let Some(package) = data.get_mut(table).and_then(Value::as_object_mut) {
                for (key, value) in package.iter_mut() {
                    if value.get("workspace").and_then(Value::as_bool) == Some(true) {
                        *value = inherited
                            .as_ref()
                            .and_then(|workspace| workspace.get(key))
                            .cloned()
                            .ok_or("native export cannot resolve Cargo workspace inheritance")?;
                    }
                }
            } else if let Some(inherited) = inherited {
                data[table] = inherited;
            }
        }
        "npm" => {
            let author = path(format, "author")?;
            if data.get(author).is_some_and(Value::is_array) {
                return Err("npm takes one author, not an author list".into());
            }
            let slot = path(format, "codeRepository")?;
            if let Some(repository) = data.get_mut(slot).filter(|v| v.is_object()) {
                *repository = repository.get("url").cloned().unwrap_or(Value::Null);
            }
        }
        "composer" => {
            if let Some(date) = data.get_mut(path(format, "datePublished")?)
                && let Some(text) = date.as_str()
            {
                *date = text.trim().replacen(' ', "T", 1).into();
            }
            if let Some(licence) = data.get_mut(path(format, "license")?) {
                for value in match licence {
                    Value::Array(values) => values.as_mut_slice(),
                    value => std::slice::from_mut(value),
                } {
                    if let Some(text) = value.as_str() {
                        *value = text
                            .split_whitespace()
                            .map(|word| {
                                if word.eq_ignore_ascii_case("or") {
                                    "OR"
                                } else if word.eq_ignore_ascii_case("and") {
                                    "AND"
                                } else {
                                    word
                                }
                            })
                            .collect::<Vec<_>>()
                            .join(" ")
                            .into();
                    }
                }
            }
        }
        "maven" => {
            // Comparison and export share the validated set of literal Maven licence URLs.
            crate::maven::licence(data, path(format, "license")?)?;
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn repository<'a>(data: &'a Value, path: &str) -> Result<Option<&'a Value>, String> {
    for slot in path.split(" | ") {
        for node in resolve(data, slot)? {
            if let Some(raw) = node.as_str()
                && !raw.trim().is_empty()
                && doi(raw).is_none()
                && swhid(raw).is_none()
            {
                return Ok(Some(node));
            }
        }
    }
    Ok(None)
}

pub(super) fn people(
    data: &Value,
    format: &str,
    term: &str,
    render: &str,
) -> Result<Vec<Person>, String> {
    let Ok(parent) = path(format, term) else {
        return Ok(Vec::new());
    };
    let part = |field| {
        let slot = path(format, &format!("{term}.{field}"))?;
        if parent == slot {
            Ok("")
        } else {
            slot.strip_prefix(parent)
                .and_then(|suffix| suffix.strip_prefix('.'))
                .ok_or_else(|| format!("unpaired {format} {term} path for {field}"))
        }
    };
    let given = part("givenName")?;
    let family = part("familyName")?;
    let id = part("@id").ok();
    let julia_entity = if format == "julia" {
        path("cff-preferred", "author.name")?.rsplit('.').next()
    } else {
        None
    };
    let mut people = Vec::new();
    for entry in resolve(data, parent)? {
        let read = |slot: &str| {
            if slot.is_empty() || (format == "npm" && entry.is_string()) {
                Ok(Some(entry))
            } else {
                super::mapped_in(entry, slot)
            }
        };
        let mut organization = false;
        let (name, given, family) = if given == family || (format == "julia" && entry.is_string()) {
            let raw = if format == "julia" {
                entry.as_str()
            } else {
                read(given)?.and_then(Value::as_str)
            };
            let Some(raw) = raw else {
                continue;
            };
            let name = match format {
                "maven" if !crate::maven::literal(raw) => continue,
                "maven" | "composer" => clean(raw),
                "julia" => clean(crate::julia::strip_email(raw)),
                _ => contact_name(raw),
            };
            let (given, family) = if format == "julia" {
                (String::new(), name.clone())
            } else if term == "author" && render != "jsonld" && !is_group_name(&name) {
                split_name(&name)
            } else {
                (String::new(), String::new())
            };
            (name, given, family)
        } else {
            let given = person_text(read(given)?, render);
            let family = person_text(read(family)?, render);
            let family = if let Some(entity) = julia_entity {
                let entity = person_text(entry.get(entity), render);
                organization = given.is_empty() && !entity.is_empty();
                let base = if organization { entity } else { family };
                [
                    person_text(entry.get("name-particle"), render),
                    base,
                    person_text(entry.get("name-suffix"), render),
                ]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
            } else {
                family
            };
            (format!("{given} {family}").trim().to_owned(), given, family)
        };
        let orcid = id.map(read).transpose()?.flatten().and_then(crate::orcid);
        if !name.is_empty() || orcid.is_some() {
            people.push(Person {
                name,
                family,
                given,
                organization,
                orcid,
            });
        }
    }
    Ok(people)
}

fn contact_name(text: &str) -> String {
    let text = text.trim();
    let boundary = text.find(['<', '(']).unwrap_or(text.len());
    let (name, mut suffix) = text.split_at(boundary);
    if let Some(email) = suffix.strip_prefix('<')
        && let Some((_, rest)) = email.split_once('>')
    {
        suffix = rest.trim_start();
    }
    let valid_suffix = suffix.is_empty()
        || suffix
            .strip_prefix('(')
            .and_then(|url| url.strip_suffix(')'))
            .is_some_and(|url| !url.contains(')'));
    clean(if valid_suffix { name } else { text })
}

fn split_name(name: &str) -> (String, String) {
    static PARTS: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../../src/citesync/shared-names.json"))
            .unwrap_or(Value::Null)
    });
    let known = |category: &str, word: &str| {
        PARTS["name_parts"][category]
            .as_array()
            .is_some_and(|words| words.iter().any(|entry| entry.as_str() == Some(word)))
    };
    let without_marks = |word: &str| {
        word.nfd()
            .filter(|ch| !is_combining_mark(*ch))
            .collect::<String>()
    };
    let suffix = |word: &str| {
        known(
            "suffixes",
            without_marks(word).to_lowercase().trim_end_matches('.'),
        )
    };
    let comma = name.split(',').map(str::trim).collect::<Vec<_>>();
    match comma.as_slice() {
        [family, given] if !family.is_empty() && !given.is_empty() && !suffix(given) => {
            return ((*given).into(), (*family).into());
        }
        [family, given, tail] if !family.is_empty() && !given.is_empty() && suffix(tail) => {
            return ((*given).into(), format!("{family} {tail}"));
        }
        _ => {}
    }
    let words = name
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    let end =
        words.len() - usize::from(words.len() > 2 && words.last().is_some_and(|word| suffix(word)));
    let particle = |word: &str| known("particles", &word.to_lowercase().replace(['’', 'ʼ'], "'"));
    let initial = |word: &&str| {
        let stripped = without_marks(word.strip_suffix('.').unwrap_or(word));
        let mut chars = stripped.chars();
        chars.next().is_some_and(char::is_alphabetic) && chars.next().is_none()
    };
    let is_upper =
        |text: &str| text.chars().any(char::is_uppercase) && !text.chars().any(char::is_lowercase);
    let is_lower =
        |text: &str| text.chars().any(char::is_lowercase) && !text.chars().any(char::is_uppercase);
    let mut start = end.saturating_sub(1);
    if end >= 4
        && particle(words[end - 3])
        && (is_lower(words[end - 3]) || is_upper(name))
        && !known(
            "given_name_ends",
            &without_marks(words[end - 2]).to_lowercase(),
        )
        && !words[end - 2..end].iter().any(initial)
    {
        start = end - 3;
    }
    while start > 1 && particle(words[start - 1]) {
        start -= 1;
    }
    (words[..start].join(" "), words[start..].join(" "))
}
