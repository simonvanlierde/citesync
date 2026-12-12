//! Identifier parsing: DOI, arXiv, SWHID, ORCID, OpenAlex and GitHub repositories.

pub(super) fn unsafe_character(ch: char) -> bool {
    ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Normalize a DOI without decoding percent escapes in a bare identifier.
pub fn doi(input: &str) -> Option<String> {
    let input = input.trim();
    let bare = if let Some(tail) = prefix(input, "doi:") {
        decode_url(tail.trim())?
    } else {
        let host = strip_prefixes(input, &["https://", "http://"]);
        let host = strip_prefixes(host, &["www."]);
        let host = strip_prefixes(host, &["dx."]);
        if let Some(tail) = prefix(host, "doi.org/") {
            decode_url(before_query(tail))?
        } else {
            input.into()
        }
    };
    let bare = bare.trim();
    let (registrant, suffix) = bare.strip_prefix("10.")?.split_once('/')?;
    // The registrant may have dot-separated subdivisions, such as 10.1000.10 (DOI Handbook 2.2.2).
    (registrant
        .split('.')
        .next()
        .is_some_and(|code| (4..=9).contains(&code.len()))
        && registrant
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        && (1..=300).contains(&suffix.chars().count())
        && !suffix
            .chars()
            .any(|ch| ch.is_whitespace() || unsafe_character(ch)))
    .then(|| bare.into())
}

fn decode_url(input: &str) -> Option<String> {
    let mut bytes = input.bytes();
    let mut result = Vec::new();
    while let Some(byte) = bytes.next() {
        let mut look = bytes.clone();
        let digit = |byte: u8| char::from(byte).to_digit(16).map(|d| d as u8);
        if byte == b'%'
            && let Some(a) = look.next().and_then(digit)
            && let Some(b) = look.next().and_then(digit)
        {
            bytes = look;
            result.push(a * 16 + b);
        } else {
            result.push(byte);
        }
    }
    String::from_utf8(result).ok()
}

pub(super) fn swhid(value: &str) -> Option<String> {
    let value = value.trim();
    let mut bits = value.strip_prefix("swh:1:")?.splitn(2, ':');
    let kind = bits.next()?;
    let mut parts = bits.next()?.split(';');
    let hash = parts.next()?;
    (matches!(kind, "cnt" | "dir" | "rev" | "rel" | "snp")
        && hash.len() == 40
        && hash.bytes().all(|c| c.is_ascii_hexdigit())
        && parts.all(|part| {
            !part.is_empty()
                && !part
                    .chars()
                    .any(|c| c.is_whitespace() || unsafe_character(c))
        }))
    .then(|| value.into())
}

fn before_query(text: &str) -> &str {
    text.split(['?', '#']).next().unwrap_or(text)
}
fn prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}
fn strip_prefixes<'a>(text: &'a str, prefixes: &[&str]) -> &'a str {
    prefixes
        .iter()
        .find_map(|value| prefix(text, value))
        .unwrap_or(text)
}

pub fn arxiv_id(text: &str) -> Option<String> {
    let text = text.trim();
    let value = if let Some(tail) = prefix(text, "arxiv:") {
        tail.trim_start()
    } else if let Some(tail) = prefix(text, "https://").or_else(|| prefix(text, "http://")) {
        let host = strip_prefixes(tail, &["www."]);
        prefix(host, "arxiv.org/abs/").or_else(|| prefix(host, "arxiv.org/pdf/"))?
    } else {
        text
    };
    let value = before_query(value);
    let value = value.strip_suffix(".pdf").unwrap_or(value);
    if value.len() > 100 {
        return None;
    }
    let (id, _) = arxiv_parts(value);
    let digits = |part: &str, len| part.len() == len && part.bytes().all(|ch| ch.is_ascii_digit());
    let valid = if let Some((subject, number)) = id.split_once('/') {
        subject.starts_with(|ch: char| ch.is_ascii_alphabetic())
            && subject
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'.' | b'-'))
            && digits(number, 7)
    } else {
        id.split_once('.').is_some_and(|(month, number)| {
            digits(month, 4) && (digits(number, 4) || digits(number, 5))
        })
    };
    valid.then(|| value.into())
}

pub fn arxiv_parts(id: &str) -> (&str, &str) {
    id.rmatch_indices(['v', 'V'])
        .next()
        .and_then(|(index, _)| {
            let suffix = id.get(index + 1..)?;
            (suffix.starts_with(|ch| ('1'..='9').contains(&ch))
                && suffix.bytes().all(|ch| ch.is_ascii_digit()))
            .then(|| id.split_at(index))
        })
        .unwrap_or((id, ""))
}

/// The `0000-0000-0000-000X` form of an ORCID iD, bare or as an orcid.org URL, in any case.
/// The check digit is not verified: see [`orcid_checksum`].
pub(super) fn orcid(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let raw = strip_prefixes(raw, &["https://", "http://"]);
    let raw = strip_prefixes(raw, &["www."]);
    let id = strip_prefixes(raw, &["orcid.org/"])
        .trim_end_matches('/')
        .to_ascii_uppercase();
    (id.len() == 19
        && id.bytes().enumerate().all(|(i, b)| match i {
            4 | 9 | 14 => b == b'-',
            18 => b.is_ascii_digit() || b == b'X',
            _ => b.is_ascii_digit(),
        }))
    .then_some(id)
}

/// Whether an iD from [`orcid`] has a valid ISO 7064 11-2 check digit.
pub(super) fn orcid_checksum(id: &str) -> bool {
    let total = id
        .bytes()
        .filter(u8::is_ascii_digit)
        .take(15)
        .fold(0, |total, digit| (total + usize::from(digit - b'0')) * 2);
    id.as_bytes().last() == b"0123456789X".get((12 - total % 11) % 11)
}

pub fn openalex_id(value: &str) -> Option<&str> {
    let bare = value.strip_prefix("https://openalex.org/").unwrap_or(value);
    let digits = bare.strip_prefix('W')?;
    ((1..=20).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit()))
        .then_some(bare)
}

/// Recognize a citation identifier without following a resolver URL.
pub fn citation_identifier(raw: &str) -> Option<(&'static str, String)> {
    if let Some(id) = doi(raw) {
        Some(("doi", id))
    } else if let Some(id) = arxiv_id(raw) {
        Some(("arxiv", id))
    } else if let Some(id) = openalex_id(raw.trim()) {
        Some(("openalex", id.into()))
    } else {
        github(raw).map(|id| ("github", id))
    }
}

fn github(raw: &str) -> Option<String> {
    let (scheme, tail) = raw.trim().split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let (host, path) = tail.split_once('/')?;
    if !host.eq_ignore_ascii_case("github.com") && !host.eq_ignore_ascii_case("www.github.com") {
        return None;
    }
    let path = path.strip_suffix('/').unwrap_or(path);
    let (owner, repo) = path.split_once('/')?;
    let alnum_dash = |ch: u8| ch.is_ascii_alphanumeric() || ch == b'-';
    if !(1..=39).contains(&owner.len())
        || !owner.bytes().all(alnum_dash)
        || !(1..=100).contains(&repo.len())
        || !repo
            .bytes()
            .all(|ch| alnum_dash(ch) || matches!(ch, b'_' | b'.'))
    {
        return None;
    }
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    (!matches!(repo, "" | "." | "..")).then(|| format!("{owner}/{repo}"))
}

#[cfg(test)]
mod tests {
    use super::{orcid, orcid_checksum};

    /// Lint, check and provider responses read an ORCID iD with this one parser.
    #[test]
    fn orcid_reads_bare_ids_and_orcid_urls_only() {
        for (raw, id) in [
            ("0000-0002-1825-0097", "0000-0002-1825-0097"),
            (
                " https://ORCID.org/0000-0002-1825-0097/ ",
                "0000-0002-1825-0097",
            ),
            (
                "http://www.orcid.org/0000-0002-1694-233x",
                "0000-0002-1694-233X",
            ),
        ] {
            assert_eq!(orcid(raw).as_deref(), Some(id), "{raw}");
        }
        for raw in [
            "https://orcıd.org/0000-0002-1825-0097",
            "https://example.org/0000-0002-1825-0097",
            "0000-0002-1825-009",
            "\u{1c}0000-0002-1825-0097",
        ] {
            assert_eq!(orcid(raw), None, "{raw:?}");
        }
        assert!(orcid_checksum("0000-0002-1825-0097") && orcid_checksum("0000-0002-1694-233X"));
        assert!(!orcid_checksum("0000-0002-1825-0096"));
    }
}
