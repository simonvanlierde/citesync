use crate::{
    crosswalk::path,
    versions::{encode_pep440, encode_semver, encode_typst},
};
use serde_json::{Map, Value};
use std::fmt::Write as _;

pub(crate) struct TemplatePerson<'a> {
    pub(crate) given: &'a str,
    pub(crate) family: &'a str,
    pub(crate) orcid: Option<&'a str>,
}

pub(crate) struct TemplateRecord<'a> {
    pub(crate) name: &'a str,
    pub(crate) version: Option<&'a str>,
    pub(crate) description: Option<&'a str>,
    pub(crate) license: Option<&'a str>,
    pub(crate) repository: Option<&'a str>,
    pub(crate) keywords: &'a [&'a str],
    pub(crate) authors: &'a [TemplatePerson<'a>],
}

type Manifest = Map<String, Value>;

const BUILD_HEADER: &str =
    "# Incomplete metadata template: review build settings, sources and dependencies.\n";
const JULIA_HEADER: &str =
    "# Incomplete metadata template: review dependencies and compat bounds.\n";
const TYPST_HEADER: &str =
    "# Incomplete metadata template: review entrypoint, compiler and exclude.\n";
const QUARTO_HEADER: &str =
    "# Incomplete metadata template: review quarto-required and contributes.\n";

/// Emit metadata-only package templates for canonical, structured software records.
/// Decline records outside the supported formatting subset as a whole.
pub(crate) fn render(record: &TemplateRecord<'_>) -> Option<(Map<String, Value>, Vec<String>)> {
    if !title_or_person(record.name, true)
        || record.authors.iter().any(|p| {
            (!p.given.is_empty() && !title_or_person(p.given, false))
                || !title_or_person(p.family, false)
                || p.given.chars().count() + p.family.chars().count() > 62
        })
        || record
            .version
            .is_some_and(|v| !short_printable(v) || !v.is_ascii() || v.len() > 32)
        || record.description.is_some_and(|v| !short_printable(v))
        || record.license.is_some_and(|v| r_license(v).is_none())
        || record.keywords.iter().any(|v| !short_printable(v))
    {
        return None;
    }

    let names: Vec<_> = record
        .authors
        .iter()
        .map(|p| {
            if p.given.is_empty() {
                p.family.to_owned()
            } else {
                format!("{} {}", p.given, p.family)
            }
        })
        .collect();
    let mut notes = Vec::new();
    let mut templates = Map::new();
    for (fmt, file) in [
        ("pep621", "pyproject.toml"),
        ("cargo", "Cargo.toml"),
        ("npm", "package.json"),
    ] {
        templates.insert(
            file.into(),
            package(fmt, file, record, &names, &mut notes)?.into(),
        );
    }
    // DESCRIPTION has no pinned slot for a title split from name, so such a record drops only
    // that template.
    if record.name.contains(": ") {
        notes.push(
            "DESCRIPTION: omitted; it has no mapped field for a title after the name.".into(),
        );
    } else {
        templates.insert(
            "DESCRIPTION".into(),
            description(record, &mut notes)?.into(),
        );
    }
    templates.insert("Project.toml".into(), julia(record, &mut notes)?.into());
    templates.insert(
        "typst.toml".into(),
        typst(record, &names, &mut notes)?.into(),
    );
    templates.insert(
        "_extension.yml".into(),
        quarto(record, &names, &mut notes)?.into(),
    );
    Some((templates, notes))
}

fn short_printable(value: &str) -> bool {
    !value.is_empty()
        && value.trim() == value
        && !value
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

fn title_or_person(value: &str, title: bool) -> bool {
    short_printable(value)
        && value.chars().count() <= 63
        && value.starts_with(|c: char| {
            c.is_alphabetic() || (title && matches!(c, '_' | '@' | '0'..='9'))
        })
        && value.chars().all(|c| {
            c.is_alphanumeric()
                || matches!(c, ' ' | '.' | '_' | '-' | '\'' | '’')
                || (title && matches!(c, ':' | '@' | '/'))
        })
}

fn put(out: &mut Manifest, fmt: &str, term: &str, value: impl Into<Value>) -> Option<()> {
    put_path(out, path(fmt, term).ok()?, value.into())
}

fn put_path(out: &mut Manifest, mapped: &str, value: Value) -> Option<()> {
    let path = mapped.strip_suffix("[]").unwrap_or(mapped);
    let mut keys = path.split('.').peekable();
    let mut node = out;
    while let Some(key) = keys.next() {
        if key.is_empty()
            || !key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            return None;
        }
        if keys.peek().is_none() {
            node.insert(key.into(), value);
            return Some(());
        }
        node = node
            .entry(key)
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()?;
    }
    None
}

fn own_key(fmt: &str, term: &str, parent: &str) -> Option<&'static str> {
    path(fmt, term)
        .ok()?
        .strip_prefix(path(fmt, parent).ok()?)?
        .strip_prefix('.')
}

fn version(
    out: &mut Manifest,
    notes: &mut Vec<String>,
    fmt: &str,
    file: &str,
    raw: Option<&str>,
) -> Option<()> {
    if let Some(raw) = raw {
        let version = match fmt {
            "pep621" => encode_pep440(raw),
            "typst" => encode_typst(raw),
            _ => encode_semver(raw),
        };
        match version {
            Ok(value) => put(out, fmt, "version", value)?,
            Err(error) => notes.push(format!("{file}: version omitted: {error}")),
        }
    } else if fmt != "julia" {
        notes.push(format!(
            "{file}: add a release version before using this template."
        ));
    }
    Some(())
}

fn package(
    fmt: &str,
    file: &str,
    r: &TemplateRecord<'_>,
    names: &[String],
    notes: &mut Vec<String>,
) -> Option<String> {
    let mut out = Map::new();
    if match fmt {
        "pep621" => {
            r.name.starts_with(|c: char| c.is_ascii_alphanumeric())
                && r.name.ends_with(|c: char| c.is_ascii_alphanumeric())
                && r.name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        }
        "cargo" => identifier(r.name, false),
        "npm" => npm_name(r.name),
        _ => return None,
    } {
        put(&mut out, fmt, "name", r.name)?;
    } else {
        notes.push(format!(
            "{file}: name omitted; choose an identifier that meets the package naming rules."
        ));
    }
    for (term, value) in [("description", r.description), ("license", r.license)] {
        if let Some(value) = value {
            put(&mut out, fmt, term, value)?;
        }
    }
    version(&mut out, notes, fmt, file, r.version)?;
    if fmt == "pep621" {
        let key = own_key(fmt, "author.givenName", "author")?;
        let authors = names
            .iter()
            .map(|name| Value::Object(Map::from_iter([(key.into(), name.as_str().into())])))
            .collect::<Vec<_>>();
        put(&mut out, fmt, "author", authors)?;
        if let Some(repository) = r.repository {
            let slot = path(fmt, "codeRepository")
                .ok()?
                .split(" | ")
                .find(|candidate| candidate.ends_with(".repository"))?;
            put_path(&mut out, slot, repository.into())?;
        }
    } else {
        if let Some(repository) = r.repository {
            put(&mut out, fmt, "codeRepository", repository)?;
        }
        if fmt == "npm" {
            out.insert("private".into(), true.into());
            if let Some(name) = names.first() {
                put(&mut out, fmt, "author.givenName", name.as_str())?;
            }
            if names.len() > 1 {
                notes.push(
                    "package.json: only the first author is carried over; npm has one author slot."
                        .into(),
                );
            }
            return Some(serde_json::to_string_pretty(&out).ok()? + "\n");
        }
        put(&mut out, fmt, "author", Value::from(names))?;
    }
    toml(BUILD_HEADER, &out)
}

fn identifier(value: &str, julia: bool) -> bool {
    value.starts_with(|c: char| c.is_ascii_alphabetic() || (julia && c == '_'))
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || (c == b'-' && !julia))
}

fn npm_name(value: &str) -> bool {
    fn part(value: &str) -> bool {
        value.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && value.bytes().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
            })
    }
    if let Some(scoped) = value.strip_prefix('@') {
        return scoped
            .split_once('/')
            .is_some_and(|(scope, name)| part(scope) && part(name));
    }
    part(value)
}

fn julia(r: &TemplateRecord<'_>, notes: &mut Vec<String>) -> Option<String> {
    let mut out = Map::new();
    if identifier(r.name, true) {
        put(&mut out, "julia", "name", r.name)?;
    } else {
        notes.push(
            "Project.toml: name omitted; a Julia package name is an identifier, such as Lensgrind."
                .into(),
        );
    }
    notes.push("Project.toml: add the uuid Pkg generates for a new package.".into());
    version(&mut out, notes, "julia", "Project.toml", r.version)?;
    if !r.authors.is_empty() {
        let given = own_key("julia", "author.givenName", "author")?;
        let family = own_key("julia", "author.familyName", "author")?;
        let authors = r
            .authors
            .iter()
            .map(|person| {
                let mut author = Map::new();
                // A whole or one-word name has no given name, and an empty one is not a name.
                if !person.given.is_empty() {
                    author.insert(given.into(), person.given.into());
                }
                author.insert(family.into(), person.family.into());
                if let Some(orcid) = person.orcid {
                    let key = own_key("julia", "author.@id", "author")?;
                    author.insert(key.into(), format!("https://orcid.org/{orcid}").into());
                }
                Some(Value::Object(author))
            })
            .collect::<Option<Vec<_>>>()?;
        put(&mut out, "julia", "author", authors)?;
    }
    toml(JULIA_HEADER, &out)
}

fn typst(r: &TemplateRecord<'_>, names: &[String], notes: &mut Vec<String>) -> Option<String> {
    let mut out = Map::new();
    if r.name.starts_with(|c: char| c.is_ascii_lowercase())
        && r.name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
    {
        put(&mut out, "typst", "name", r.name)?;
    } else {
        notes.push("typst.toml: name omitted; use lower-case letters, numbers and hyphens, such as lensgrind.".into());
    }
    version(&mut out, notes, "typst", "typst.toml", r.version)?;
    if !names.is_empty() {
        put(&mut out, "typst", "author", Value::from(names))?;
    }
    for (term, value) in [
        ("license", r.license),
        ("description", r.description),
        ("codeRepository", r.repository),
    ] {
        if let Some(value) = value {
            put(&mut out, "typst", term, value)?;
        }
    }
    if !r.keywords.is_empty() {
        put(&mut out, "typst", "keywords", r.keywords.to_vec())?;
    }
    notes.push("typst.toml: add the entrypoint and compiler version.".into());
    if !names.is_empty() {
        notes.push("typst.toml: add a handle or email to each author.".into());
    }
    let missing: Vec<_> = [
        ("authors", names.is_empty()),
        ("license", r.license.is_none()),
        ("description", r.description.is_none()),
    ]
    .into_iter()
    .filter_map(|(term, missing)| missing.then_some(term))
    .collect();
    if !missing.is_empty() {
        notes.push(format!(
            "typst.toml: add {}; typst/packages requires them.",
            missing.join(", ")
        ));
    }
    toml(TYPST_HEADER, &out)
}

fn quarto(r: &TemplateRecord<'_>, names: &[String], notes: &mut Vec<String>) -> Option<String> {
    let mut out = Map::new();
    put(&mut out, "quarto", "name", r.name)?;
    version(&mut out, notes, "quarto", "_extension.yml", r.version)?;
    if let Some(name) = names.first() {
        put(&mut out, "quarto", "author", name.as_str())?;
    }
    if names.len() > 1 {
        notes.push(
            "_extension.yml: only the first author is carried over; Quarto has one author string."
                .into(),
        );
    }
    notes.push(
        "_extension.yml: add quarto-required and contributes under _extensions/<name>/.".into(),
    );
    let mut output = QUARTO_HEADER.to_owned();
    for (key, value) in out {
        let value = value.as_str()?;
        let title = key == path("quarto", "name").ok()?;
        // Numeric titles can be YAML numbers, dates or strings. Leave them to the complete writer.
        if title && value.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let quoted = value.contains(": ")
            || value.ends_with(':')
            || value.starts_with('@')
            || matches!(
                value,
                "true" | "True" | "TRUE" | "false" | "False" | "FALSE" | "null" | "Null" | "NULL"
            );
        if quoted && value.contains('\'') {
            writeln!(output, "{key}: {}", quote(value)?).ok()?;
        } else if quoted {
            writeln!(output, "{key}: '{value}'").ok()?;
        } else {
            writeln!(output, "{key}: {value}").ok()?;
        }
    }
    Some(output)
}

fn description(r: &TemplateRecord<'_>, notes: &mut Vec<String>) -> Option<String> {
    let field = |term| path("r-description", term).ok();
    let mut out = String::new();
    let name = r.name;
    if name.len() > 1
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.ends_with(|c: char| c.is_ascii_alphanumeric())
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.')
    {
        writeln!(out, "{}: {name}", field("name")?).ok()?;
    } else {
        notes.push(
            "DESCRIPTION: Package omitted; use letters, numbers and dots, starting with a letter."
                .into(),
        );
    }
    notes.push("DESCRIPTION: add a Title, a one-line summary in title case.".into());
    if let Some(v) = r.version.filter(|v| {
        v.contains(['.', '-'])
            // R reads each component as a 32-bit integer and rejects the version past that.
            && v.split(['.', '-'])
                .all(|p| p.bytes().all(|c| c.is_ascii_digit()) && p.parse::<i32>().is_ok())
    }) {
        writeln!(out, "{}: {v}", field("version")?).ok()?;
    } else {
        notes.push(
            "DESCRIPTION: Version omitted; R needs two or more numbers, such as 1.4.0.".into(),
        );
    }
    let role = field("author")?;
    let role_slot = role.strip_suffix("[role=aut]")?;
    if !r.authors.is_empty() {
        let mut people = Vec::new();
        for p in r.authors {
            // A whole name with no given part, such as an organisation's, goes in given alone.
            let mut person = if p.given.is_empty() {
                format!("    person({}, role = \"aut\"", quote(p.family)?)
            } else {
                format!(
                    "    person({}, {}, role = \"aut\"",
                    quote(p.given)?,
                    quote(p.family)?
                )
            };
            if let Some(orcid) = p.orcid {
                let (comment, identifier) = field("author.@id")?
                    .strip_prefix(role)?
                    .strip_prefix('.')?
                    .split_once('.')?;
                write!(person, ", {comment} = c({identifier} = {})", quote(orcid)?).ok()?;
            }
            person.push(')');
            people.push(person);
        }
        writeln!(out, "{role_slot}: c(\n{}\n  )", people.join(",\n")).ok()?;
    }
    notes.push("DESCRIPTION: give the maintainer the role cre and an email, as CRAN asks.".into());
    if let Some(value) = r.description {
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
        writeln!(out, "{}: {value}", field("description")?).ok()?;
    }
    if let Some(value) = r.license {
        writeln!(out, "{}: {}", field("license")?, r_license(value)?).ok()?;
        notes.push(
            "DESCRIPTION: check License against R's licence names; MIT and BSD add + file LICENSE."
                .into(),
        );
    }
    // The row reads `URL + BugReports`; a writer puts the repository in URL.
    if let Some(repository) = r.repository {
        let (url, _) = field("codeRepository")?.split_once(" + ")?;
        if repository.contains(|c: char| c.is_whitespace() || c == ',') {
            notes.push("DESCRIPTION: URL omitted; the repository URL has a space or comma.".into());
        } else {
            writeln!(out, "{url}: {repository}").ok()?;
        }
    }
    out.push_str("Encoding: UTF-8\n");
    Some(out)
}

fn r_license(value: &str) -> Option<String> {
    let mut choices = Vec::new();
    for part in value.split(" OR ") {
        if part.is_empty()
            || !part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'+'))
        {
            return None;
        }
        if let Some((family, rest)) = part.split_once('-')
            && ["GPL", "AGPL", "LGPL", "ALGPL"].contains(&family)
            && let Some((version, variant)) = rest.split_once('-')
        {
            let version = version.strip_suffix(".0").unwrap_or(version);
            let mut pieces = version.split('.');
            if pieces.next().is_some_and(single_digit)
                && pieces.next().is_none_or(single_digit)
                && pieces.next().is_none()
            {
                match variant {
                    "or-later" => choices.push(format!("{family} (>= {version})")),
                    "only" => choices.push(format!("{family}-{version}")),
                    _ => return None,
                }
                continue;
            }
            return None;
        }
        if part.contains("GPL-") {
            return None;
        }
        choices.push(part.to_owned());
    }
    Some(choices.join(" | "))
}

fn single_digit(value: &str) -> bool {
    value.len() == 1 && value.bytes().all(|c| c.is_ascii_digit())
}

fn quote(value: &str) -> Option<String> {
    serde_json::to_string(value).ok()
}

fn toml(header: &str, root: &Manifest) -> Option<String> {
    fn emit(
        out: &mut String,
        table: &Manifest,
        path: &str,
        array: bool,
        wrote: &mut bool,
    ) -> Option<()> {
        let table_list = |items: &[Value]| !items.is_empty() && items.iter().all(Value::is_object);
        let mut scalars = Vec::new();
        let mut children = Vec::new();
        for (key, value) in table {
            if value.is_object() || value.as_array().is_some_and(|v| table_list(v)) {
                children.push((key, value));
            } else {
                scalars.push((key, value));
            }
        }
        if !scalars.is_empty() || (children.is_empty() && !path.is_empty()) {
            if *wrote {
                out.push('\n');
            }
            if !path.is_empty() {
                if array {
                    writeln!(out, "[[{path}]]").ok()?;
                } else {
                    writeln!(out, "[{path}]").ok()?;
                }
            }
            for (key, value) in scalars {
                if let Some(items) = value.as_array() {
                    let items = items
                        .iter()
                        .map(|item| quote(item.as_str()?))
                        .collect::<Option<Vec<_>>>()?;
                    writeln!(out, "{key} = [{}]", items.join(", ")).ok()?;
                } else {
                    writeln!(out, "{key} = {}", quote(value.as_str()?)?).ok()?;
                }
            }
            *wrote = true;
        }
        for (key, value) in children {
            let child = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            if let Some(table) = value.as_object() {
                emit(out, table, &child, false, wrote)?;
            } else {
                for item in value.as_array()? {
                    emit(out, item.as_object()?, &child, true, wrote)?;
                }
            }
        }
        Some(())
    }
    let mut output = header.to_owned();
    emit(&mut output, root, "", false, &mut false)?;
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Author<'a> {
        given: &'a str,
        family: &'a str,
    }

    #[derive(Deserialize)]
    struct Fixture<'a> {
        name: &'a str,
        version: Option<&'a str>,
        description: Option<String>,
        license: Option<&'a str>,
        repository: Option<&'a str>,
        #[serde(default)]
        keywords: Vec<&'a str>,
        #[serde(default, borrow)]
        authors: Vec<Author<'a>>,
        files: Vec<(String, String)>,
        notes: Vec<String>,
    }

    #[test]
    fn exact_template_bytes_and_notes_from_python() -> Result<(), String> {
        let fixtures: Vec<Fixture> = serde_json::from_str(FIXTURES).map_err(|e| e.to_string())?;
        for fixture in fixtures {
            let authors = fixture
                .authors
                .iter()
                .map(|author| TemplatePerson {
                    given: author.given,
                    family: author.family,
                    orcid: None,
                })
                .collect::<Vec<_>>();
            let record = TemplateRecord {
                name: fixture.name,
                version: fixture.version,
                description: fixture.description.as_deref(),
                license: fixture.license,
                repository: fixture.repository,
                keywords: &fixture.keywords,
                authors: &authors,
            };
            let (files, notes) = render(&record).ok_or_else(|| fixture.name.to_owned())?;
            assert_eq!(
                files.into_iter().collect::<Vec<_>>(),
                fixture
                    .files
                    .into_iter()
                    .map(|(key, value)| (key, Value::from(value)))
                    .collect::<Vec<_>>(),
                "files for {}",
                fixture.name
            );
            assert_eq!(notes, fixture.notes, "notes for {}", fixture.name);
        }
        Ok(())
    }

    #[test]
    fn declines_records_outside_the_plain_scalar_subset() {
        let record = TemplateRecord {
            name: "lensgrind",
            version: Some("1.2.3"),
            description: None,
            license: None,
            repository: None,
            keywords: &[],
            authors: &[],
        };
        assert!(render(&record).is_some());
        assert!(
            render(&TemplateRecord {
                name: "one\ntwo",
                ..record
            })
            .is_none()
        );
        assert!(
            render(&TemplateRecord {
                license: Some("MIT AND Apache-2.0"),
                ..record
            })
            .is_none()
        );
    }

    #[test]
    fn unmapped_description_fields_drop_only_that_template() -> Result<(), String> {
        let plain = TemplateRecord {
            name: "lensgrind",
            version: Some("1.2.3"),
            description: None,
            license: None,
            repository: None,
            keywords: &[],
            authors: &[],
        };
        let (_, notes) = render(&TemplateRecord {
            name: "Lensgrind: Gauge field instruments",
            ..plain
        })
        .ok_or("declined a split title")?;
        assert!(
            notes
                .iter()
                .any(|note| note.starts_with("DESCRIPTION: omitted"))
        );
        let record = TemplateRecord {
            repository: Some("https://example.org/lensgrind"),
            ..plain
        };
        let (files, notes) = render(&record).ok_or("declined a repository")?;
        assert!(
            files["DESCRIPTION"]
                .as_str()
                .is_some_and(|text| text.contains("\nURL: https://example.org/lensgrind\n"))
        );
        for file in [
            "pyproject.toml",
            "Cargo.toml",
            "package.json",
            "Project.toml",
            "typst.toml",
            "_extension.yml",
        ] {
            assert!(files.contains_key(file), "{file} missing");
        }
        assert!(
            files["Cargo.toml"]
                .as_str()
                .is_some_and(|toml| toml.contains("https://example.org/lensgrind"))
        );
        assert!(
            !notes
                .iter()
                .any(|note| note.starts_with("DESCRIPTION: omitted"))
        );
        Ok(())
    }

    #[test]
    fn description_omits_versions_beyond_the_r_integer_range() {
        let record = |version| TemplateRecord {
            name: "lensgrind",
            version: Some(version),
            description: None,
            license: None,
            repository: None,
            keywords: &[],
            authors: &[],
        };
        for (version, kept) in [
            ("2147483647.0", true),
            ("1.2-3", true),
            ("2147483648.0", false),
            ("1.99999999999999999999999.0", false),
            ("1.+2", false),
        ] {
            let (files, notes) = render(&record(version)).unwrap();
            let description = files["DESCRIPTION"].as_str().unwrap();
            assert_eq!(
                description.contains(&format!("\nVersion: {version}\n")),
                kept,
                "{version}"
            );
            assert_eq!(
                notes
                    .iter()
                    .any(|note| note.starts_with("DESCRIPTION: Version omitted")),
                !kept,
                "{version}"
            );
        }
    }

    // Recorded from the v0.10.0 Python package templates.
    const FIXTURES: &str = r###"
[
  {
    "name": "lensgrind",
    "version": "1.2.3",
    "description": "Gauge field instruments",
    "license": "MIT",
    "keywords": ["gauges", "optics"],
    "authors": [{"given": "Ada", "family": "Lens"}],
    "files": [
      ["pyproject.toml", "# Incomplete metadata template: review build settings, sources and dependencies.\n[project]\nname = \"lensgrind\"\ndescription = \"Gauge field instruments\"\nlicense = \"MIT\"\nversion = \"1.2.3\"\n\n[[project.authors]]\nname = \"Ada Lens\"\n"],
      ["Cargo.toml", "# Incomplete metadata template: review build settings, sources and dependencies.\n[package]\nname = \"lensgrind\"\ndescription = \"Gauge field instruments\"\nlicense = \"MIT\"\nversion = \"1.2.3\"\nauthors = [\"Ada Lens\"]\n"],
      ["package.json", "{\n  \"name\": \"lensgrind\",\n  \"description\": \"Gauge field instruments\",\n  \"license\": \"MIT\",\n  \"version\": \"1.2.3\",\n  \"private\": true,\n  \"author\": {\n    \"name\": \"Ada Lens\"\n  }\n}\n"],
      ["DESCRIPTION", "Package: lensgrind\nVersion: 1.2.3\nAuthors@R: c(\n    person(\"Ada\", \"Lens\", role = \"aut\")\n  )\nDescription: Gauge field instruments\nLicense: MIT\nEncoding: UTF-8\n"],
      ["Project.toml", "# Incomplete metadata template: review dependencies and compat bounds.\nname = \"lensgrind\"\nversion = \"1.2.3\"\n\n[[authors]]\ngiven-names = \"Ada\"\nfamily-names = \"Lens\"\n"],
      ["typst.toml", "# Incomplete metadata template: review entrypoint, compiler and exclude.\n[package]\nname = \"lensgrind\"\nversion = \"1.2.3\"\nauthors = [\"Ada Lens\"]\nlicense = \"MIT\"\ndescription = \"Gauge field instruments\"\nkeywords = [\"gauges\", \"optics\"]\n"],
      ["_extension.yml", "# Incomplete metadata template: review quarto-required and contributes.\ntitle: lensgrind\nversion: 1.2.3\nauthor: Ada Lens\n"]
    ],
    "notes": [
      "DESCRIPTION: add a Title, a one-line summary in title case.",
      "DESCRIPTION: give the maintainer the role cre and an email, as CRAN asks.",
      "DESCRIPTION: check License against R's licence names; MIT and BSD add + file LICENSE.",
      "Project.toml: add the uuid Pkg generates for a new package.",
      "typst.toml: add the entrypoint and compiler version.",
      "typst.toml: add a handle or email to each author.",
      "_extension.yml: add quarto-required and contributes under _extensions/<name>/."
    ]
  },
  {
    "name": "Lensgrind Gauge field instruments",
    "authors": [{"given": "Ada", "family": "Lens"}, {"given": "Léonie", "family": "D’Alembert"}],
    "files": [
      ["pyproject.toml", "# Incomplete metadata template: review build settings, sources and dependencies.\n[[project.authors]]\nname = \"Ada Lens\"\n\n[[project.authors]]\nname = \"Léonie D’Alembert\"\n"],
      ["Cargo.toml", "# Incomplete metadata template: review build settings, sources and dependencies.\n[package]\nauthors = [\"Ada Lens\", \"Léonie D’Alembert\"]\n"],
      ["package.json", "{\n  \"private\": true,\n  \"author\": {\n    \"name\": \"Ada Lens\"\n  }\n}\n"],
      ["DESCRIPTION", "Authors@R: c(\n    person(\"Ada\", \"Lens\", role = \"aut\"),\n    person(\"Léonie\", \"D’Alembert\", role = \"aut\")\n  )\nEncoding: UTF-8\n"],
      ["Project.toml", "# Incomplete metadata template: review dependencies and compat bounds.\n[[authors]]\ngiven-names = \"Ada\"\nfamily-names = \"Lens\"\n\n[[authors]]\ngiven-names = \"Léonie\"\nfamily-names = \"D’Alembert\"\n"],
      ["typst.toml", "# Incomplete metadata template: review entrypoint, compiler and exclude.\n[package]\nauthors = [\"Ada Lens\", \"Léonie D’Alembert\"]\n"],
      ["_extension.yml", "# Incomplete metadata template: review quarto-required and contributes.\ntitle: Lensgrind Gauge field instruments\nauthor: Ada Lens\n"]
    ],
    "notes": [
      "pyproject.toml: name omitted; choose an identifier that meets the package naming rules.",
      "pyproject.toml: add a release version before using this template.",
      "Cargo.toml: name omitted; choose an identifier that meets the package naming rules.",
      "Cargo.toml: add a release version before using this template.",
      "package.json: name omitted; choose an identifier that meets the package naming rules.",
      "package.json: add a release version before using this template.",
      "package.json: only the first author is carried over; npm has one author slot.",
      "DESCRIPTION: Package omitted; use letters, numbers and dots, starting with a letter.",
      "DESCRIPTION: add a Title, a one-line summary in title case.",
      "DESCRIPTION: Version omitted; R needs two or more numbers, such as 1.4.0.",
      "DESCRIPTION: give the maintainer the role cre and an email, as CRAN asks.",
      "Project.toml: name omitted; a Julia package name is an identifier, such as Lensgrind.",
      "Project.toml: add the uuid Pkg generates for a new package.",
      "typst.toml: name omitted; use lower-case letters, numbers and hyphens, such as lensgrind.",
      "typst.toml: add a release version before using this template.",
      "typst.toml: add the entrypoint and compiler version.",
      "typst.toml: add a handle or email to each author.",
      "typst.toml: add license, description; typst/packages requires them.",
      "_extension.yml: add a release version before using this template.",
      "_extension.yml: only the first author is carried over; Quarto has one author string.",
      "_extension.yml: add quarto-required and contributes under _extensions/<name>/."
    ]
  },
  {
    "name": "Lens Gauge",
    "version": "2.1rc2",
    "license": "GPL-3.0-or-later OR MIT",
    "authors": [{"given": "Ada", "family": "Lens"}, {"given": "Léonie", "family": "D’Alembert"}],
    "files": [
      ["pyproject.toml", "# Incomplete metadata template: review build settings, sources and dependencies.\n[project]\nlicense = \"GPL-3.0-or-later OR MIT\"\nversion = \"2.1rc2\"\n\n[[project.authors]]\nname = \"Ada Lens\"\n\n[[project.authors]]\nname = \"Léonie D’Alembert\"\n"],
      ["Cargo.toml", "# Incomplete metadata template: review build settings, sources and dependencies.\n[package]\nlicense = \"GPL-3.0-or-later OR MIT\"\nversion = \"2.1.0-rc.2\"\nauthors = [\"Ada Lens\", \"Léonie D’Alembert\"]\n"],
      ["package.json", "{\n  \"license\": \"GPL-3.0-or-later OR MIT\",\n  \"version\": \"2.1.0-rc.2\",\n  \"private\": true,\n  \"author\": {\n    \"name\": \"Ada Lens\"\n  }\n}\n"],
      ["DESCRIPTION", "Authors@R: c(\n    person(\"Ada\", \"Lens\", role = \"aut\"),\n    person(\"Léonie\", \"D’Alembert\", role = \"aut\")\n  )\nLicense: GPL (>= 3) | MIT\nEncoding: UTF-8\n"],
      ["Project.toml", "# Incomplete metadata template: review dependencies and compat bounds.\nversion = \"2.1.0-rc.2\"\n\n[[authors]]\ngiven-names = \"Ada\"\nfamily-names = \"Lens\"\n\n[[authors]]\ngiven-names = \"Léonie\"\nfamily-names = \"D’Alembert\"\n"],
      ["typst.toml", "# Incomplete metadata template: review entrypoint, compiler and exclude.\n[package]\nauthors = [\"Ada Lens\", \"Léonie D’Alembert\"]\nlicense = \"GPL-3.0-or-later OR MIT\"\n"],
      ["_extension.yml", "# Incomplete metadata template: review quarto-required and contributes.\ntitle: Lens Gauge\nversion: 2.1.0-rc.2\nauthor: Ada Lens\n"]
    ],
    "notes": [
      "pyproject.toml: name omitted; choose an identifier that meets the package naming rules.",
      "Cargo.toml: name omitted; choose an identifier that meets the package naming rules.",
      "package.json: name omitted; choose an identifier that meets the package naming rules.",
      "package.json: only the first author is carried over; npm has one author slot.",
      "DESCRIPTION: Package omitted; use letters, numbers and dots, starting with a letter.",
      "DESCRIPTION: add a Title, a one-line summary in title case.",
      "DESCRIPTION: Version omitted; R needs two or more numbers, such as 1.4.0.",
      "DESCRIPTION: give the maintainer the role cre and an email, as CRAN asks.",
      "DESCRIPTION: check License against R's licence names; MIT and BSD add + file LICENSE.",
      "Project.toml: name omitted; a Julia package name is an identifier, such as Lensgrind.",
      "Project.toml: add the uuid Pkg generates for a new package.",
      "typst.toml: name omitted; use lower-case letters, numbers and hyphens, such as lensgrind.",
      "typst.toml: version omitted: Typst package versions are major.minor.patch only, not 2.1.0-rc.2",
      "typst.toml: add the entrypoint and compiler version.",
      "typst.toml: add a handle or email to each author.",
      "typst.toml: add description; typst/packages requires them.",
      "_extension.yml: only the first author is carried over; Quarto has one author string.",
      "_extension.yml: add quarto-required and contributes under _extensions/<name>/."
    ]
  },
  {
    "name": "lensgrind",
    "version": "0.4",
    "files": [
      ["pyproject.toml", "# Incomplete metadata template: review build settings, sources and dependencies.\n[project]\nname = \"lensgrind\"\nversion = \"0.4\"\nauthors = []\n"],
      ["Cargo.toml", "# Incomplete metadata template: review build settings, sources and dependencies.\n[package]\nname = \"lensgrind\"\nversion = \"0.4.0\"\nauthors = []\n"],
      ["package.json", "{\n  \"name\": \"lensgrind\",\n  \"version\": \"0.4.0\",\n  \"private\": true\n}\n"],
      ["DESCRIPTION", "Package: lensgrind\nVersion: 0.4\nEncoding: UTF-8\n"],
      ["Project.toml", "# Incomplete metadata template: review dependencies and compat bounds.\nname = \"lensgrind\"\nversion = \"0.4.0\"\n"],
      ["typst.toml", "# Incomplete metadata template: review entrypoint, compiler and exclude.\n[package]\nname = \"lensgrind\"\nversion = \"0.4.0\"\n"],
      ["_extension.yml", "# Incomplete metadata template: review quarto-required and contributes.\ntitle: lensgrind\nversion: 0.4.0\n"]
    ],
    "notes": [
      "DESCRIPTION: add a Title, a one-line summary in title case.",
      "DESCRIPTION: give the maintainer the role cre and an email, as CRAN asks.",
      "Project.toml: add the uuid Pkg generates for a new package.",
      "typst.toml: add the entrypoint and compiler version.",
      "typst.toml: add authors, license, description; typst/packages requires them.",
      "_extension.yml: add quarto-required and contributes under _extensions/<name>/."
    ]
  }
]
"###;
}
