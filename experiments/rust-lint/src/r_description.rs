//! Read DESCRIPTION without evaluating R or loading package code.

use crate::{Report, crosswalk, finding, unreadable};
use serde_json::{Map, Value, json};

const FORMAT: &str = "r-description";
const TOKENS: &str = "Authors@R supports only literal person(), c(), strings and NULL";
const GRAMMAR: &str = "Authors@R supports only bounded, literal person() and c() calls";
type Notice = (&'static str, &'static str);

pub(super) fn lint<'a>(file: &'a str, text: &str) -> Report<'a> {
    match record(text) {
        Ok((_, notes)) => Report {
            file,
            findings: notes
                .into_iter()
                .map(|(term, message)| {
                    finding(file, Some(term.into()), "metadata-omitted", message.into())
                })
                .collect(),
        },
        Err(message) => unreadable(file, message),
    }
}

pub(super) fn parse(text: &str) -> Result<Value, String> {
    record(text).map(|(data, _)| data)
}

fn record(text: &str) -> Result<(Value, Vec<Notice>), String> {
    if text.starts_with('\u{feff}') {
        return Err("starts with a byte order mark: save it as UTF-8 without one".into());
    }
    let normal;
    let text = if text.contains("\r\n") {
        normal = text.replace("\r\n", "\n");
        &normal
    } else {
        text
    };
    let mut fields = dcf(text)?;
    if let Some(encoding) = fields.get("Encoding")
        && !matches!(
            encoding.to_ascii_lowercase().replace('_', "-").as_str(),
            "utf-8" | "utf8" | "ascii"
        )
    {
        return Err("Save DESCRIPTION as UTF-8 and update Encoding before importing".into());
    }
    let name = crosswalk::path(FORMAT, "name")?;
    let Some(package) = fields.get(name).filter(|pkg| {
        let b = pkg.as_bytes();
        b.len() >= 2
            && b[0].is_ascii_alphabetic()
            && b.last().is_some_and(u8::is_ascii_alphanumeric)
            && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'.')
    }) else {
        return Err("DESCRIPTION needs a valid Package field".into());
    };
    // The pinned Package mapping composes the citation name with the optional DCF Title.
    if let Some(title) = fields.get("Title").filter(|title| !title.is_empty()) {
        fields.insert(name, format!("{package}: {title}"));
    }
    let mut notes = Vec::new();
    let date = crosswalk::path(FORMAT, "datePublished")?;
    if fields.get(date).is_some_and(|value| {
        !value.is_empty()
            && (value.len() != 10 || crate::citation_export::date_parts(value).is_none())
    }) {
        fields.shift_remove(date);
        notes.push((
            "datePublished",
            "Use an ISO date (YYYY-MM-DD); the R Date value was omitted.",
        ));
    }
    let author_field = crosswalk::path(FORMAT, "author")?
        .split_once('[')
        .ok_or("expected a mapped R person list")?
        .0;
    let mut people = Vec::new();
    let expression = fields.shift_remove(author_field);
    if let Some(text) = &expression {
        let tokens = tokens(text)?;
        let mut tokens = tokens.as_slice();
        let value = literal(&mut tokens, 0)
            .filter(|_| tokens.is_empty())
            .ok_or(GRAMMAR)?;
        if !matches!(value, Literal::Call(..)) {
            return Err(GRAMMAR.into());
        }
        people_from(value, &mut people, &mut notes)?;
    } else if fields.contains_key("Author") || fields.contains_key("Maintainer") {
        notes.push(("author", "Author and Maintainer prose is not parsed; supply literal Authors@R with explicit roles."));
    }
    let license = crosswalk::path(FORMAT, "license")?;
    if let Some(value) = fields
        .shift_remove(license)
        .filter(|value| !value.is_empty())
    {
        let expression = value
            .split('|')
            .map(|part| r_license(part.trim()))
            .collect::<Vec<_>>()
            .join(" OR ");
        match crate::core_metadata::licence(&expression) {
            Ok(canonical) if !canonical.contains("LicenseRef-") => { fields.insert(license, canonical); }
            _ => notes.push(("license", "The licence needs review: use an explicit SPDX expression; external licence files are not read.")),
        }
    }
    if let Some(url) = fields.get("URL") {
        let mut urls = url
            .split(|ch: char| ch.is_whitespace() || ch == ',')
            .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
            .peekable();
        if urls.peek().is_some() {
            let mut repository = None;
            let mut multiple = false;
            for url in urls {
                if repository_url(url)? {
                    multiple |= repository.is_some_and(|previous| previous != url);
                    repository = Some(url);
                }
            }
            if repository.is_none() || multiple {
                notes.push(("codeRepository", "URL does not identify one supported repository URL; review the repository field."));
            }
        }
    }
    let mut data: Map<_, _> = fields
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.into()))
        .collect();
    if expression.is_some() {
        data.insert(author_field.to_owned(), people.into());
    }
    Ok((data.into(), notes))
}

fn dcf(text: &str) -> Result<indexmap::IndexMap<&str, String>, &'static str> {
    let mut fields = indexmap::IndexMap::<_, String>::new();
    let mut key = "";
    let mut ended = false;
    for line in text.split([
        '\r', '\n', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
    ]) {
        if line.trim().is_empty() {
            ended = !fields.is_empty();
        } else if ended {
            return Err("DESCRIPTION must contain a single DCF record");
        } else if line.starts_with(char::is_whitespace) {
            let field = fields
                .get_mut(key)
                .ok_or("DESCRIPTION continuation has no field")?;
            field.push(' ');
            field.push_str(line.trim());
        } else {
            let (field, value) = line
                .split_once(':')
                .filter(|(field, _)| {
                    field
                        .as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_alphabetic)
                        && field
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"@.-".contains(&c))
                })
                .ok_or("DESCRIPTION needs unique Field: value lines")?;
            if fields
                .insert(field, value.trim_start().to_owned())
                .is_some()
            {
                return Err("DESCRIPTION needs unique Field: value lines");
            }
            key = field;
        }
    }
    Ok(fields)
}

#[derive(Clone, Copy)]
enum Token<'a> {
    Word(&'a str),
    String(&'a str),
    Punct(char),
}

fn tokens(mut text: &str) -> Result<Vec<Token<'_>>, &'static str> {
    let mut out = Vec::new();
    while let Some(ch) = text.trim_start().chars().next() {
        text = text.trim_start();
        let (token, length) = match ch {
            '\'' | '"' => {
                let mut escaped = false;
                let end = text[1..]
                    .char_indices()
                    .find_map(|(i, next)| {
                        if escaped {
                            escaped = false;
                        } else if next == '\\' {
                            escaped = true;
                        } else if next == ch {
                            return Some(i + 1);
                        }
                        None
                    })
                    .ok_or(TOKENS)?;
                (Token::String(&text[1..end]), end + 1)
            }
            '(' | ')' | ',' | '=' => (Token::Punct(ch), 1),
            ch if ch.is_ascii_alphabetic() => {
                let end = text
                    .bytes()
                    .take_while(|c| c.is_ascii_alphanumeric() || b"_.".contains(c))
                    .count();
                (Token::Word(&text[..end]), end)
            }
            _ => return Err(TOKENS),
        };
        out.push(token);
        text = &text[length..];
    }
    Ok(out)
}

enum Literal<'a> {
    Null,
    String(String),
    Call(&'a str, Vec<(Option<&'a str>, Literal<'a>)>),
}

fn literal<'a>(tokens: &mut &[Token<'a>], depth: usize) -> Option<Literal<'a>> {
    if depth > 16 {
        return None;
    }
    let (&token, rest) = tokens.split_first()?;
    *tokens = rest;
    match token {
        Token::Word("NULL") => Some(Literal::Null),
        Token::String(text) => string(text).map(Literal::String),
        Token::Word(name @ ("person" | "c")) => {
            let [Token::Punct('('), rest @ ..] = *tokens else {
                return None;
            };
            *tokens = rest;
            let mut args = Vec::new();
            loop {
                if let [Token::Punct(')'), rest @ ..] = *tokens {
                    *tokens = rest;
                    return Some(Literal::Call(name, args));
                }
                let key = if let [Token::Word(key), Token::Punct('='), rest @ ..] = *tokens {
                    *tokens = rest;
                    Some(*key)
                } else {
                    None
                };
                args.push((key, literal(tokens, depth + 1)?));
                if let [Token::Punct(','), rest @ ..] = *tokens {
                    *tokens = rest;
                }
            }
        }
        _ => None,
    }
}

fn string(text: &str) -> Option<String> {
    let mut chars = text.chars().peekable();
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            if matches!(ch, '\0' | '\r' | '\n') {
                return None;
            }
            out.push(ch);
            continue;
        }
        let escaped = chars.next()?;
        let decoded = match escaped {
            '\\' | '\'' | '"' => escaped,
            'a' => '\x07',
            'b' => '\x08',
            'f' => '\x0c',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'v' => '\x0b',
            'x' | 'u' | 'U' => {
                let digits = if escaped == 'x' {
                    2
                } else if escaped == 'u' {
                    4
                } else {
                    8
                };
                char::from_u32((0..digits).try_fold(0_u32, |value, _| {
                    Some(value * 16 + chars.next()?.to_digit(16)?)
                })?)?
            }
            '0'..='7' => {
                let mut value = escaped.to_digit(8)?;
                for _ in 0..2 {
                    let Some(digit) = chars.peek().and_then(|ch| ch.to_digit(8)) else {
                        break;
                    };
                    chars.next();
                    value = value * 8 + digit;
                }
                char::from_u32(value)?
            }
            'N' => return None,
            other => {
                out.push('\\');
                other
            }
        };
        out.push(decoded);
    }
    Some(out)
}

fn strings<'a>(value: Option<&'a Literal<'_>>) -> Result<Vec<&'a str>, &'static str> {
    match value {
        None | Some(Literal::Null) => Ok(Vec::new()),
        Some(Literal::String(value)) => Ok(Some(value.trim())
            .filter(|s| !s.is_empty())
            .into_iter()
            .collect()),
        Some(Literal::Call("c", args)) if args.iter().all(|(key, _)| key.is_none()) => {
            let mut result = Vec::new();
            for (_, child) in args {
                result.extend(strings(Some(child))?);
            }
            Ok(result)
        }
        _ => Err("Authors@R person fields must be strings, c(strings), or NULL"),
    }
}

fn people_from(
    value: Literal<'_>,
    people: &mut Vec<Value>,
    notes: &mut Vec<Notice>,
) -> Result<(), &'static str> {
    let Literal::Call(name, args) = value else {
        return Err("Authors@R c() must contain literal person() calls");
    };
    if name == "c" {
        for (key, child) in args {
            if key.is_some() {
                return Err("Authors@R c() must contain literal person() calls");
            }
            people_from(child, people, notes)?;
        }
        return Ok(());
    }
    let mut fields = indexmap::IndexMap::new();
    let mut positional = ["given", "family"].into_iter();
    for (key, value) in args {
        let key = key.or_else(|| positional.next()).unwrap_or_default();
        if !matches!(key, "given" | "family" | "email" | "role" | "comment")
            || fields.insert(key, value).is_some()
        {
            return Err("Authors@R needs unique named person fields after given and family");
        }
    }
    let given = strings(fields.get("given"))?.join(" ");
    let family = strings(fields.get("family"))?.join(" ");
    if given.is_empty() && family.is_empty() {
        return Err("Authors@R person needs a name");
    }
    if given
        .chars()
        .chain(family.chars())
        .any(|ch| ch.is_control() && !ch.is_whitespace())
    {
        return Err("Authors@R person name contains a control character");
    }
    let mut person = Map::new();
    if !given.is_empty() {
        person.insert("given".into(), given.into());
    }
    if !family.is_empty() {
        person.insert("family".into(), family.into());
    }
    if let Some(Literal::Call(name, args)) = fields.get("comment") {
        if *name != "c"
            || args
                .iter()
                .any(|(key, value)| key.is_none() || !matches!(value, Literal::String(_)))
        {
            return Err(r#"Authors@R comment supports c(ORCID = "...")"#);
        }
        let mut id = None;
        for (key, value) in args {
            if let (Some("ORCID"), Literal::String(text)) = (key, value)
                && id.replace(text).is_some()
            {
                return Err("Authors@R repeats ORCID");
            }
        }
        if let Some(id) = id {
            let id = crate::orcid(&json!(id)).ok_or("author ORCID must be an ORCID iD or URL")?;
            person.insert(
                "comment".into(),
                json!({"ORCID": format!("https://orcid.org/{id}")}),
            );
        }
    } else {
        strings(fields.get("comment"))?;
    }
    strings(fields.get("email"))?;
    let mut roles = strings(fields.get("role"))?;
    if roles.contains(&"aut") {
        roles.retain(|role| *role != "ctb");
    } else if !roles.contains(&"ctb") {
        notes.push(("author", "A person without the R aut or ctb role was omitted; maintainer status alone is not authorship."));
    }
    person.insert("role".into(), json!(roles));
    people.push(person.into());
    Ok(())
}

fn r_license(part: &str) -> String {
    if part == "BSD_2_clause" {
        return "BSD-2-Clause".into();
    }
    if part == "BSD_3_clause" {
        return "BSD-3-Clause".into();
    }
    for kind in ["GPL", "LGPL", "AGPL"] {
        let Some(tail) = part.strip_prefix(kind) else {
            continue;
        };
        let tail = tail.trim_start();
        let (version, suffix) = if let Some(tail) = tail.strip_prefix('-') {
            (tail, "only")
        } else if let Some(tail) = tail.strip_prefix('(').and_then(|v| v.strip_suffix(')')) {
            let tail = tail.trim_start();
            if let Some(version) = tail.strip_prefix(">=") {
                (version.trim(), "or-later")
            } else if let Some(version) = tail.strip_prefix("==") {
                (version.trim(), "only")
            } else {
                continue;
            }
        } else {
            continue;
        };
        let numbers = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        let version = match version.split_once('.') {
            Some((major, minor)) if numbers(major) && numbers(minor) => version.to_owned(),
            None if numbers(version) => format!("{version}.0"),
            _ => continue,
        };
        return format!("{kind}-{version}-{suffix}");
    }
    part.to_owned()
}

fn repository_url(url: &str) -> Result<bool, &'static str> {
    let tail = url.split_once("://").map_or("", |(_, tail)| tail);
    let authority = tail.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    if host.contains(['[', ']']) {
        let bracketed = host
            .strip_prefix('[')
            .and_then(|host| host.split_once(']'))
            .map(|(address, _)| address)
            .ok_or("URL contains an invalid repository address")?;
        let future = bracketed
            .strip_prefix('v')
            .and_then(|address| address.split_once('.'))
            .is_some_and(|(version, tail)| {
                !version.is_empty()
                    && version.bytes().all(|b| b.is_ascii_hexdigit())
                    && !tail.is_empty()
            });
        if !future && bracketed.parse::<std::net::Ipv6Addr>().is_err() {
            return Err("URL contains an invalid repository address");
        }
        return Ok(false);
    }
    let host = host
        .split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let path = tail[authority.len()..]
        .split(['?', '#'])
        .next()
        .unwrap_or_default();
    Ok(matches!(
        host.as_str(),
        "github.com" | "gitlab.com" | "codeberg.org" | "bitbucket.org"
    ) && path.trim_matches('/').split('/').count() == 2)
}

pub(super) fn authors(data: &Value) -> Result<Vec<crate::people::Author>, String> {
    let parent = crosswalk::path(FORMAT, "author")?;
    let leaf = |term| {
        crosswalk::path(FORMAT, term)?
            .strip_prefix(parent)
            .and_then(|tail| tail.strip_prefix('.'))
            .ok_or_else(|| format!("expected a mapped R name field for {term}"))
    };
    let (given, family, id) = (
        leaf("author.givenName")?,
        leaf("author.familyName")?,
        leaf("author.@id")?,
    );
    crosswalk::resolve(data, parent)?
        .into_iter()
        .map(|person| {
            let text = |slot| {
                crosswalk::scalar_at(person, slot)
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            };
            let id = crosswalk::scalar_at(person, id).and_then(crate::orcid);
            if let Some(family) = text(family) {
                crate::people::Author::new(text(given), Some(family), id)
            } else {
                crate::people::given_only(text(given), id)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_description_target_is_never_rewritten() -> Result<(), String> {
        let allow = ["version".to_owned()];
        let rules = crate::sync::SyncRules {
            manifest_write_terms: Some(&allow),
            ..Default::default()
        };
        let plan = crate::sync::plan_repo_sync(
            "codemeta.json",
            r#"{"@context":"https://w3id.org/codemeta/4.0","version":"2.0"}"#,
            "DESCRIPTION",
            "Package: lensgauge\r\nVersion: 1.0\r\n",
            &[],
            true,
            &rules,
        )?;
        assert_eq!(plan.report.error_count(), 1);
        assert!(plan.replacement.is_none());
        Ok(())
    }
}
