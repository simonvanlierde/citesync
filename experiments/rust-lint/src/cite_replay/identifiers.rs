pub(super) enum Query {
    Doi(String),
    Arxiv(String),
    OpenAlex(String),
    GitHub(String),
}

impl Query {
    pub(super) fn parse(text: &str) -> Option<Self> {
        if let Some(doi) = doi(text) {
            Some(Self::Doi(doi))
        } else if let Some(arxiv) = arxiv(text) {
            Some(Self::Arxiv(arxiv))
        } else if let Some(work) = openalex(text.trim()) {
            Some(Self::OpenAlex(work.into()))
        } else {
            github(text).map(Self::GitHub)
        }
    }
}

fn before_query(text: &str) -> &str {
    text.split(['#', '?']).next().unwrap_or_default()
}

fn prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.get(..prefix.len())?
        .eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

fn strip_prefixes<'a>(text: &'a str, prefixes: &[&str]) -> &'a str {
    prefixes
        .iter()
        .find_map(|value| prefix(text, value))
        .unwrap_or(text)
}

pub(crate) fn doi(text: &str) -> Option<String> {
    let text = text.trim();
    let bare = if let Some(tail) = prefix(text, "doi:") {
        percent_decode(tail.trim())?
    } else {
        let host = strip_prefixes(text, &["https://", "http://"]);
        let host = strip_prefixes(host, &["www."]);
        let host = strip_prefixes(host, &["dx."]);
        if let Some(tail) = prefix(host, "doi.org/") {
            percent_decode(before_query(tail))?
        } else {
            text.into()
        }
    };
    let bare = bare.trim();
    let (prefix, suffix) = bare.split_once('/')?;
    let registrant = prefix.strip_prefix("10.")?;
    ((4..=9).contains(&registrant.len())
        && registrant.bytes().all(|ch| ch.is_ascii_digit())
        && (1..=300).contains(&suffix.chars().count())
        && !suffix
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace()))
    .then(|| bare.into())
}

fn percent_decode(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut decoded = Vec::new();
    while let Some(ch) = bytes.next() {
        let digit = |byte: u8| char::from(byte).to_digit(16).map(|d| d as u8);
        let mut after = bytes.clone();
        if ch == b'%'
            && let Some(a) = after.next().and_then(digit)
            && let Some(b) = after.next().and_then(digit)
        {
            decoded.push(a * 16 + b);
            bytes = after;
        } else {
            decoded.push(ch);
        }
    }
    String::from_utf8(decoded).ok()
}

pub(crate) fn arxiv(text: &str) -> Option<String> {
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

pub(super) fn arxiv_parts(id: &str) -> (&str, &str) {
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

pub(super) fn openalex(text: &str) -> Option<&str> {
    let value = text.strip_prefix("https://openalex.org/").unwrap_or(text);
    let digits = value.strip_prefix('W')?;
    ((1..=20).contains(&digits.len()) && digits.bytes().all(|ch| ch.is_ascii_digit()))
        .then_some(value)
}

fn github(text: &str) -> Option<String> {
    let text = text.trim();
    let host = prefix(text, "https://").or_else(|| prefix(text, "http://"))?;
    let host = strip_prefixes(host, &["www."]);
    let path = prefix(host, "github.com/")?;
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
