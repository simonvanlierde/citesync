use crate::{arxiv_id, doi};

use super::openalex_id;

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
