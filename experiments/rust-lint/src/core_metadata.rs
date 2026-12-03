//! Read distribution headers without loading package code or making the import writable.

use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

use crate::{Report, finding, syntax::quote, unreadable};

const FORMAT: &str = "pkg-info";
type Headers = IndexMap<String, Vec<String>>;

pub(super) fn lint<'a>(file: &'a str, text: &str) -> Report<'a> {
    let (_, notice) = match parse_record(text) {
        Ok(record) => record,
        Err(error) => return unreadable(file, error),
    };
    report(file, notice)
}

#[cfg(any(test, target_arch = "wasm32"))]
pub(super) fn playground_lint<'a>(file: &'a str, text: &str) -> Option<Report<'a>> {
    let headers = read_headers(text).ok()?;
    let (author, contact) = author_slots().ok()?;
    // Complex CSV and email syntax needs Python's import diagnostics.
    if headers
        .get(&author.to_ascii_lowercase())
        .is_some_and(|values| values.iter().any(|value| value.contains(['"', '\n'])))
        || headers
            .get(&contact.to_ascii_lowercase())
            .is_some_and(|values| {
                values.len() != 1 || !values.first().is_some_and(|value| simple_contact(value))
            })
    {
        return None;
    }
    let (expression, legacy) = licence_slots().ok()?;
    // The pinned parsers agree on simple IDs and legacy prose, but can disagree on expression syntax.
    if one(&headers, expression, false)
        .ok()?
        .or(one(&headers, legacy, false).ok()?)
        .is_some_and(|value| !simple_licence(value))
    {
        return None;
    }
    let (_, notice) = parse_headers(&headers).ok()?;
    Some(report(file, notice))
}

#[cfg(any(test, target_arch = "wasm32"))]
fn simple_contact(value: &str) -> bool {
    let value = value.trim();
    let address = match value.split_once('<') {
        Some((name, address))
            if name
                .bytes()
                .all(|b| b.is_ascii_alphabetic() || b" .-'".contains(&b)) =>
        {
            let Some(address) = address.strip_suffix('>') else {
                return false;
            };
            address
        }
        Some(_) => return false,
        None => value,
    };
    address.split_once('@').is_some_and(|(local, domain)| {
        local.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-+".contains(&b))
        }) && domain.split('.').all(|label| {
            !label.is_empty()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    })
}

#[cfg(any(test, target_arch = "wasm32"))]
fn simple_licence(value: &str) -> bool {
    let mut words = value.split_ascii_whitespace();
    let Some(first) = words.next() else {
        return false;
    };
    if words.clone().next().is_none() {
        return first
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b));
    }
    std::iter::once(first).chain(words).all(|word| {
        word.bytes().all(|b| b.is_ascii_alphabetic())
            && !["AND", "OR", "WITH"]
                .iter()
                .any(|op| word.eq_ignore_ascii_case(op))
    })
}

fn report<'a>(file: &'a str, notice: Option<&str>) -> Report<'a> {
    Report {
        file,
        findings: notice
            .into_iter()
            .map(|message| {
                finding(
                    file,
                    Some("license".into()),
                    "metadata-omitted",
                    message.into(),
                )
            })
            .collect(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn parse(text: &str) -> Result<Value, String> {
    parse_record(text).map(|(record, _)| record)
}

fn author_slots() -> Result<(&'static str, &'static str), String> {
    crate::crosswalk::path(FORMAT, "author")?
        .split_once(" + ")
        .and_then(|(a, b)| Some((a.strip_suffix("[]")?, b.strip_suffix("[]")?)))
        .ok_or_else(|| "expected two mapped author header lists".into())
}

fn licence_slots() -> Result<(&'static str, &'static str), String> {
    crate::crosswalk::path(FORMAT, "license")?
        .split_once(" | ")
        .ok_or_else(|| "expected mapped modern and legacy licence headers".into())
}

fn parse_record(text: &str) -> Result<(Value, Option<&'static str>), String> {
    parse_headers(&read_headers(text)?)
}

fn parse_headers(headers: &Headers) -> Result<(Value, Option<&'static str>), String> {
    let version = one(headers, "Metadata-Version", true)?.unwrap_or_default();
    if !matches!(
        version,
        "1.0" | "1.1" | "1.2" | "2.1" | "2.2" | "2.3" | "2.4" | "2.5" | "2.6"
    ) {
        return Err(format!(
            "unsupported Metadata-Version {}; citesync reads 1.0 to 2.6",
            quote(version)
        ));
    }

    let slot = |term| crate::crosswalk::path(FORMAT, term);
    let mut record = Map::new();
    let name = slot("name")?;
    let package_version = slot("version")?;
    let name_value = one(headers, name, true)?.unwrap_or_default();
    let version_value = one(headers, package_version, true)?.unwrap_or_default();
    if !package_name(name_value) {
        return Err(format!(
            "invalid Name or Version: name is invalid: {}",
            quote(name_value)
        ));
    }
    if pep440_rs::Version::from_str(version_value).is_err() {
        return Err(format!(
            "invalid Name or Version: Invalid version: {}",
            quote(version_value)
        ));
    }
    record.insert(name.into(), name_value.into());
    record.insert(package_version.into(), version_value.into());
    let description = slot("description")?;
    if let Some(summary) = one(headers, description, false)? {
        record.insert(description.into(), summary.into());
    }
    let keywords = slot("keywords")?;
    if let Some(words) = one(headers, keywords, false)? {
        let words = words
            .split(',')
            .map(str::trim)
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>();
        record.insert(keywords.into(), json!(words));
    }

    let (author, contact) = author_slots()?;
    for (header, names) in authors(headers, author, contact)? {
        if !names.is_empty() {
            record.insert(header.into(), json!(names));
        }
    }

    let repositories = slot("codeRepository")?;
    let (links, home) = repositories
        .split_once('[')
        .and_then(|(links, _)| Some((links, repositories.rsplit_once(" | ")?.1)))
        .ok_or("expected mapped project URL alternatives")?;
    if let Some(urls) = headers.get(&links.to_ascii_lowercase()) {
        record.insert(links.into(), project_urls(urls)?);
    }
    if let Some(url) = one(headers, home, false)? {
        record.insert(home.into(), url.into());
    }

    let (current, legacy) = licence_slots()?;
    let (expression, fallback) = (one(headers, current, false)?, one(headers, legacy, false)?);
    let notice = if let Some((header, text)) = expression
        .map(|text| (current, text))
        .or_else(|| fallback.map(|text| (legacy, text)))
    {
        match licence(text) {
            Ok(canonical) if canonical.contains("LicenseRef-") => Some(
                "LicenseRef has no public SPDX licence URL; review this licence in each citation file.",
            ),
            Ok(canonical) => {
                record.insert(header.into(), canonical.into());
                None
            }
            Err(error) if header == current => return Err(error),
            Err(_) => Some(
                "Legacy License text is not an SPDX expression; set License-Expression before converting it.",
            ),
        }
    } else {
        None
    };

    Ok((Value::Object(record), notice))
}

fn read_headers(text: &str) -> Result<Headers, String> {
    if text.len() > crate::MAX_BYTES {
        return Err("use a metadata file smaller than 1 MB".into());
    }
    let normalized;
    let text = if text.contains('\r') {
        normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        &normalized
    } else {
        text
    };
    let mut headers = Headers::new();
    let mut previous: Option<String> = None;
    for line in text.lines() {
        if line.is_empty() {
            break;
        }
        if line.chars().any(|ch| ch != '\t' && ch.is_control()) {
            return Err("malformed metadata headers: invalid control character".into());
        }
        if line.starts_with([' ', '\t']) {
            let value = previous
                .as_ref()
                .and_then(|key| headers.get_mut(key))
                .and_then(|values| values.last_mut())
                .ok_or("malformed metadata headers: FirstHeaderLineIsContinuationDefect")?;
            value.push(' ');
            value.push_str(line.trim_start());
            continue;
        }
        let (key, value) = line
            .split_once(':')
            .filter(|(key, _)| {
                !key.is_empty() && key.bytes().all(|byte| matches!(byte, 33..=57 | 59..=126))
            })
            .ok_or("malformed metadata headers: MissingHeaderBodySeparatorDefect")?;
        let key = key.to_ascii_lowercase();
        headers
            .entry(key.clone())
            .or_default()
            .push(value.trim_start().into());
        previous = Some(key);
    }
    Ok(headers)
}

fn one<'a>(headers: &'a Headers, name: &str, required: bool) -> Result<Option<&'a str>, String> {
    let values = headers.get(&name.to_ascii_lowercase());
    if values.is_some_and(|values| values.len() > 1) {
        return Err(format!("{name} must appear only once"));
    }
    let value = values
        .and_then(|values| values.first())
        .map(|value| value.trim())
        .filter(|value| !value.is_empty());
    if required && value.is_none() {
        return Err(format!("missing {name} header"));
    }
    Ok(value)
}

fn package_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(byte))
}

fn project_urls(urls: &[String]) -> Result<Value, String> {
    let mut by_label = IndexMap::new();
    for raw in urls {
        let (label, url) = raw
            .split_once(',')
            .map(|(label, url)| (label.trim(), url.trim()))
            .filter(|(label, url)| !label.is_empty() && !url.is_empty())
            .ok_or("Project-URL must contain a label, comma and URL")?;
        let key: String = label
            .to_lowercase()
            .chars()
            .filter(|ch| ch.is_alphanumeric())
            .collect();
        if by_label.contains_key(&key) && by_label[&key] != url {
            return Err(format!(
                "Project-URL has conflicting values for {}",
                quote(label)
            ));
        }
        by_label.insert(key, url);
    }
    Ok(Value::Array(
        by_label
            .into_iter()
            .map(|(label, url)| json!({"label": label, "url": url}))
            .collect(),
    ))
}

pub(super) fn licence(raw: &str) -> Result<String, String> {
    // Core Metadata folds the case of registered IDs, unlike the default SPDX parser.
    static IDS: LazyLock<HashMap<String, &str>> = LazyLock::new(|| {
        spdx::identifiers::LICENSES
            .iter()
            .map(|id| id.name)
            .chain(spdx::identifiers::EXCEPTIONS.iter().map(|id| id.name))
            .map(|name| (name.to_ascii_lowercase(), name))
            .collect()
    });
    let canonical = raw
        .split_whitespace()
        .map(|word| {
            let start = word.len() - word.trim_start_matches('(').len();
            let end = word.trim_end_matches(')').len().max(start);
            let expression = &word[start..end];
            let name = expression.trim_end_matches('+');
            let suffix = &expression[name.len()..];
            let key = name.to_ascii_lowercase();
            let known = match key.as_str() {
                "and" => Some("AND"),
                "or" => Some("OR"),
                "with" => Some("WITH"),
                _ => IDS.get(&key).copied(),
            };
            known.map_or_else(
                || {
                    if key.starts_with("licenseref-")
                        && let Some(suffix) = expression.get("licenseref-".len()..)
                    {
                        format!("{}LicenseRef-{suffix}{}", &word[..start], &word[end..])
                    } else {
                        word.to_owned()
                    }
                },
                |id| format!("{}{id}{suffix}{}", &word[..start], &word[end..]),
            )
        })
        .collect::<Vec<_>>()
        .join(" ");
    spdx::Expression::parse_mode(
        &canonical,
        spdx::ParseMode {
            allow_deprecated: true,
            allow_postfix_plus_on_gpl: true,
            ..spdx::ParseMode::STRICT
        },
    )
    .map_err(|error| {
        use spdx::error::Reason;
        if let Some(word) = canonical.get(error.span.clone()) {
            let before = canonical.get(..error.span.start).unwrap_or_default();
            if matches!(error.reason, Reason::UnknownException)
                || (matches!(error.reason, Reason::UnknownTerm)
                    && before.split_whitespace().next_back() == Some("WITH"))
            {
                return format!(
                    "invalid License-Expression: Unknown license exception: {}",
                    quote(&word.to_ascii_lowercase())
                );
            }
            if matches!(error.reason, Reason::UnknownLicense)
                || (matches!(error.reason, Reason::UnknownTerm)
                    && canonical.split_whitespace().count() == 1)
            {
                return format!(
                    "invalid License-Expression: Unknown license: {}",
                    quote(&word.to_ascii_lowercase())
                );
            }
        }
        format!(
            "invalid License-Expression: Invalid license expression: {}",
            quote(raw)
        )
    })?;
    if let Some(word) = canonical
        .split([' ', '(', ')'])
        .find(|word| word.to_ascii_lowercase().starts_with("documentref-"))
    {
        return Err(format!(
            "invalid License-Expression: Unknown license: {}",
            quote(&word.to_ascii_lowercase())
        ));
    }
    Ok(canonical)
}

fn authors<'a>(
    headers: &Headers,
    author: &'a str,
    contact: &'a str,
) -> Result<[(&'a str, Vec<String>); 2], String> {
    let values = |name: &str| {
        headers
            .get(&name.to_ascii_lowercase())
            .into_iter()
            .flatten()
    };
    let mut names = IndexMap::new();
    for header in values(author) {
        let mut pieces: Vec<String> = Vec::new();
        for value in split_quoted(header, false)? {
            let name = clean_name(value)?;
            let suffix = name.trim_end_matches('.').to_ascii_lowercase();
            if matches!(
                suffix.as_str(),
                "inc" | "llc" | "ltd" | "gmbh" | "pbc" | "corp"
            ) && let Some(previous) = pieces.last_mut()
            {
                previous.push_str(", ");
                previous.push_str(&name);
            } else if !name.is_empty() && suffix != "et al" {
                pieces.push(name);
            }
        }
        for name in pieces {
            names.entry(name.to_lowercase()).or_insert(name);
        }
    }
    let mut contacts = IndexMap::new();
    for header in values(contact) {
        for value in split_quoted(header, true)? {
            let (display, address) = if let Some((display, address)) = value.rsplit_once('<') {
                (display, address.strip_suffix('>').unwrap_or_default())
            } else {
                ("", value)
            };
            if !address.split_once('@').is_some_and(|(local, domain)| {
                !local.is_empty() && !domain.is_empty() && !domain.contains('@')
            }) || address
                .chars()
                .any(|ch| ch.is_whitespace() || "<>()".contains(ch))
            {
                return Err(
                    "Author-email must contain valid addresses with optional display names".into(),
                );
            }
            let name = clean_name(display)?;
            if name.is_empty() {
                continue;
            }
            let key = name.to_lowercase();
            if contacts
                .get(&key)
                .is_some_and(|(_, prior)| *prior != address)
            {
                return Err(format!(
                    "Author-email gives conflicting addresses for {}",
                    quote(&name)
                ));
            }
            contacts.insert(key, (name, address));
        }
    }
    let email_names = contacts
        .into_iter()
        .filter(|(key, _)| !names.contains_key(key))
        .map(|(_, (name, _))| name)
        .collect();
    Ok([
        (author, names.into_values().collect()),
        (contact, email_names),
    ])
}

fn split_quoted(text: &str, mail: bool) -> Result<Vec<&str>, String> {
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    let mut parts = Vec::new();
    for (index, ch) in text.char_indices() {
        if escaped {
            escaped = false;
        } else if mail && quoted && ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            quoted = !quoted;
        } else if !quoted && ch == ',' {
            parts.push(text[start..index].trim());
            start = index + 1;
        }
    }
    if quoted || escaped {
        return Err("cannot read Author names: unterminated quoted name".into());
    }
    parts.push(text[start..].trim());
    Ok(parts)
}

fn clean_name(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.contains("=?") {
        return Err("native metadata reading does not yet support encoded author headers".into());
    }
    let value = value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(value);
    let value = value
        .replace("\"\"", "\"")
        .replace("\\\"", "\"")
        .replace("\\\\", "\\");
    Ok(value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .nfc()
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELEASE: &str = "Metadata-Version: 2.6\nName: lensgrind\nVersion: 1.4.0\n";

    #[test]
    fn playground_leaves_ambiguous_spdx_syntax_to_python() {
        for header in [
            "License: GPL-2.0++",
            "License: LGPL-2.0+",
            "License: MIT OR Apache-2.0",
            "License-Expression: \u{85}MIT",
            "License-Expression: GPL-2.0++",
        ] {
            assert!(
                playground_lint("METADATA", &format!("{RELEASE}{header}\n")).is_none(),
                "{header}"
            );
        }
        for header in [
            "License-Expression: MIT",
            "License: Ask the author",
            "License-Expression: LicenseRef-Lab",
        ] {
            assert!(
                playground_lint("METADATA", &format!("{RELEASE}{header}\n")).is_some(),
                "{header}"
            );
        }
    }

    #[test]
    fn lint_warns_when_a_licence_cannot_be_imported() {
        for header in [
            "License: Ask the author",
            "License-Expression: licenseref-Private",
        ] {
            let report = crate::lint("PKG-INFO", format!("{RELEASE}{header}\n").as_bytes());
            assert_eq!(report.exit_code(), 0);
            assert_eq!(report.findings.len(), 1);
            assert_eq!(report.findings[0].rule, "metadata-omitted");
            assert_eq!(report.findings[0].term.as_deref(), Some("license"));
        }
    }

    #[test]
    fn reads_headers_only_and_resolves_imported_fields() -> Result<(), String> {
        let text = format!(
            "{RELEASE}Summary: Measure\n optics.\nAuthor: \"Aster, Labs\", Ada Example\n\
             Author-email: Ada Example <ada@example.org>, \"Grace, Jr.\" <grace@example.org>\n\
             License-Expression: apache-2.0\nProject-URL: Source Code, https://example.org/repo\n\
             Keywords: optics, light\n\nNot a header: ignored\n"
        );
        let actual = parse(&text.replace('\n', "\r\n"))?;
        for (term, expected) in [
            ("name", json!(["lensgrind"])),
            ("version", json!(["1.4.0"])),
            ("description", json!(["Measure optics."])),
            (
                "author",
                json!(["Aster, Labs", "Ada Example", "Grace, Jr."]),
            ),
            ("license", json!(["Apache-2.0"])),
            ("codeRepository", json!(["https://example.org/repo"])),
            ("keywords", json!([["optics", "light"]])),
        ] {
            let path = crate::crosswalk::path(FORMAT, term)?;
            assert_eq!(json!(crate::crosswalk::resolve(&actual, path)?), expected);
        }
        Ok(())
    }

    #[test]
    fn rejects_bad_release_headers_and_never_uses_legacy_prose_as_a_licence() -> Result<(), String>
    {
        for (text, problem) in [
            (
                RELEASE.replace("2.6", "3.0"),
                "unsupported Metadata-Version",
            ),
            (RELEASE.replace("Version: 1.4.0\n", ""), "missing Version"),
            (
                format!("{RELEASE}name: duplicate\n"),
                "Name must appear only once",
            ),
            (
                format!("{RELEASE}broken header\n"),
                "MissingHeaderBodySeparatorDefect",
            ),
            (
                format!("{RELEASE}License-Expression: Apache-2.0 OR Not-a-Licence\n"),
                "invalid License-Expression",
            ),
            (
                format!("{RELEASE}Author-email: not-address\n"),
                "Author-email must contain valid addresses",
            ),
            (
                format!(
                    "{RELEASE}Project-URL: Source code, https://example.org/a\nProject-URL: source-code, https://example.org/b\n"
                ),
                "Project-URL has conflicting values",
            ),
        ] {
            assert!(
                parse(&text).is_err_and(|error| error.contains(problem)),
                "{problem}"
            );
        }
        let path = crate::crosswalk::path(FORMAT, "license")?;
        for header in [
            "License: Ask the author",
            "License-Expression: LicenseRef-Private",
        ] {
            let actual = parse(&format!("{RELEASE}{header}\n"))?;
            assert!(crate::crosswalk::resolve(&actual, path)?.is_empty());
        }
        Ok(())
    }

    #[test]
    fn import_remains_read_only_even_when_version_writes_are_enabled() -> Result<(), String> {
        let source = r#"{"@context":"https://w3id.org/codemeta/4.0","version":"2.0.0"}"#;
        let plan = crate::sync::plan_repo_sync(
            "codemeta.json",
            source,
            "METADATA",
            RELEASE,
            &[],
            true,
            &crate::sync::SyncRules::default(),
        )?;
        assert_eq!(plan.report.error_count(), 1);
        assert!(plan.replacement.is_none());
        assert_eq!(plan.fixed, 0);
        Ok(())
    }

    #[test]
    fn accepts_deprecated_ids_and_gnu_plus_in_core_metadata() -> Result<(), String> {
        for (raw, expected) in [
            ("GPL-2.0", "GPL-2.0"),
            ("GPL-2.0+", "GPL-2.0+"),
            ("GPL-2.0-only+", "GPL-2.0-only+"),
            ("BSD-2-Clause-FreeBSD", "BSD-2-Clause-FreeBSD"),
            ("mit or apache-2.0", "MIT OR Apache-2.0"),
        ] {
            assert_eq!(licence(raw)?, expected);
        }
        Ok(())
    }
}
