use crate::crosswalk;
use serde_json::Value;

pub(super) enum RepositorySlot {
    Scalar(&'static str),
    ObjectUrl(&'static str),
    Related {
        array: &'static str,
        leaf: &'static str,
        position: usize,
        ambiguous: bool,
    },
}

impl RepositorySlot {
    pub(super) fn write_json(&self, data: &mut Value, replacement: String) -> Result<(), String> {
        let target = match self {
            Self::Scalar(slot) => crosswalk::scalar_at_mut(data, slot),
            Self::ObjectUrl(slot) => {
                crosswalk::scalar_at_mut(data, slot).and_then(|value| value.get_mut("url"))
            }
            Self::Related {
                array,
                leaf,
                position,
                ambiguous,
            } => {
                if *ambiguous {
                    return Err(
                        "multiple related identifiers could be the Zenodo repository".into(),
                    );
                }
                data.get_mut(array)
                    .and_then(|value| value.get_mut(*position))
                    .and_then(|row| row.get_mut(leaf))
            }
        };
        let target = target.ok_or("the mapped repository URL disappeared")?;
        if !target.is_string() {
            return Err("the mapped repository URL is not a string".into());
        }
        *target = replacement.into();
        Ok(())
    }
}

pub(super) fn json_repository(
    data: &Value,
    path: &'static str,
    format: &str,
) -> Result<Option<(RepositorySlot, String)>, String> {
    for slot in path.split(" | ") {
        if let Some((array, filtered)) = slot.split_once('[') {
            let (filter, leaf) = filtered
                .split_once("].")
                .ok_or("unsupported filtered repository path")?;
            let (key, predicate) = filter
                .split_once('=')
                .ok_or("unsupported repository filter")?;
            if ![array, key, leaf]
                .iter()
                .all(|part| !part.is_empty() && !part.contains(['.', ' ', '[', ']']))
            {
                return Err("unsupported filtered repository path".into());
            }
            let Some(entries) = data.get(array) else {
                continue;
            };
            let entries = entries
                .as_array()
                .ok_or("expected an array of related identifiers")?;
            let mut candidates = entries.iter().enumerate().filter_map(|(index, row)| {
                let relation = row.get(key)?;
                if !crate::items(relation)
                    .iter()
                    .any(|value| value.as_str() == Some(predicate))
                {
                    return None;
                }
                let text = row.get(leaf)?.as_str()?;
                usable_repo(text).then_some((index, text))
            });
            if let Some((position, text)) = candidates.next() {
                let slot = RepositorySlot::Related {
                    array,
                    leaf,
                    position,
                    ambiguous: candidates.next().is_some(),
                };
                return Ok(Some((slot, text.into())));
            }
            continue;
        }
        let Some(value) = crosswalk::scalar_at(data, slot) else {
            continue;
        };
        let (location, text) = if format == "npm" && value.is_object() {
            (
                RepositorySlot::ObjectUrl(slot),
                value.get("url").and_then(Value::as_str),
            )
        } else {
            (RepositorySlot::Scalar(slot), value.as_str())
        };
        if let Some(text) = text.filter(|text| usable_repo(text)) {
            return Ok(Some((location, text.into())));
        }
    }
    Ok(None)
}

pub(super) fn usable_repo(raw: &str) -> bool {
    let text = raw.trim();
    if text.is_empty() || text.starts_with("swh:1:") {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    let doi = [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi:",
    ]
    .iter()
    .find_map(|prefix| lower.strip_prefix(prefix))
    .unwrap_or(&lower)
    .trim_start();
    !doi.strip_prefix("10.").is_some_and(|tail| {
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        let rest = &tail[digits..];
        digits > 0 && (rest.starts_with('/') || rest.starts_with("%2f"))
    })
}

pub(super) fn repository_decode(raw: &str, format: &str) -> String {
    let raw = raw.trim();
    let mut url = raw.strip_prefix("git+").unwrap_or(raw).to_owned();
    if format == "npm" && repository_pair(&url) {
        url = format!("github:{url}");
    }
    if let Some((scheme, repo)) = url.split_once(':') {
        let host = match scheme {
            "github" => Some("github.com"),
            "gitlab" => Some("gitlab.com"),
            "bitbucket" => Some("bitbucket.org"),
            _ => None,
        };
        if let Some(host) = host.filter(|_| repository_pair(repo)) {
            url = format!("https://{host}/{repo}");
        }
    }
    if let Some((host, path)) = ssh_remote(&url) {
        url = format!("https://{host}/{path}");
    }
    while url.ends_with('/') || url.ends_with(".git") {
        url.truncate(
            url.trim_end_matches('/')
                .trim_end_matches(".git")
                .trim_end()
                .len(),
        );
    }
    url
}

fn repository_pair(text: &str) -> bool {
    let Some((owner, name)) = text.split_once('/') else {
        return false;
    };
    [owner, name].iter().all(|part| {
        !part.is_empty()
            && part
                .chars()
                .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.'))
    })
}

fn ssh_remote(text: &str) -> Option<(&str, &str)> {
    if let Some(tail) = text.strip_prefix("ssh://git@") {
        let (authority, path) = tail.split_once('/')?;
        if path.is_empty() {
            return None;
        }
        let (host, rest) = host_prefix(authority)?;
        if !rest.is_empty()
            && !rest
                .strip_prefix(':')
                .is_some_and(|port| port.bytes().all(|byte| byte.is_ascii_digit()))
        {
            return None;
        }
        return Some((host, path));
    }
    let (host, rest) = host_prefix(text.strip_prefix("git@")?)?;
    let path = rest.strip_prefix([':', '/'])?;
    (!path.is_empty()).then_some((host, path))
}

fn host_prefix(text: &str) -> Option<(&str, &str)> {
    if let Some(ip) = text.strip_prefix('[') {
        let (host, _) = ip.split_once(']')?;
        if host.is_empty() || host.contains(['/', '[']) {
            return None;
        }
        return Some(text.split_at(host.len() + 2));
    }
    let end = text.find(['/', ':', '[', ']']).unwrap_or(text.len());
    (end > 0).then(|| text.split_at(end))
}

pub(super) fn repository_key(decoded: &str) -> String {
    let Some((netloc, path)) = netloc_path(decoded) else {
        return decoded.into();
    };
    let host = netloc
        .rsplit_once('@')
        .map_or(netloc, |(_, host)| host)
        .to_lowercase();
    let mut host = host.as_str();
    while let Some(tail) = host.strip_prefix("www.") {
        host = tail;
    }
    let owned;
    let mut path = if host == "github.com" {
        owned = path.to_lowercase();
        owned.as_str()
    } else {
        path
    };
    loop {
        let old = path;
        path = path
            .trim_end_matches('/')
            .strip_suffix(".git")
            .unwrap_or(path.trim_end_matches('/'));
        path = match host {
            "gitlab.com" => path
                .split('/')
                .scan(0, |offset, part| {
                    let start = *offset;
                    *offset += part.len() + 1;
                    Some((start.saturating_sub(1), part))
                })
                .find(|(offset, part)| *offset > 1 && *part == "-")
                .map_or(path, |(offset, _)| &path[..offset]),
            "github.com" => ref_tail(path, &["tree", "blob"]).unwrap_or(path),
            "codeberg.org" | "gitea.com" | "bitbucket.org" => {
                ref_tail(path, &["src"]).unwrap_or(path)
            }
            _ => path,
        };
        if old == path {
            break;
        }
    }
    format!("https://{host}{path}")
}

fn ref_tail<'a>(path: &'a str, markers: &[&str]) -> Option<&'a str> {
    let mut parts = path.strip_prefix('/')?.split('/');
    let owner = parts.next().filter(|part| !part.is_empty())?;
    let repo = parts.next().filter(|part| !part.is_empty())?;
    markers
        .contains(&parts.next()?)
        .then(|| &path[..owner.len() + repo.len() + 2])
}

fn netloc_path(url: &str) -> Option<(&str, &str)> {
    let location = if let Some(relative) = url.strip_prefix("//") {
        relative
    } else {
        let (scheme, tail) = url.split_once("://")?;
        if !scheme
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
            || !scheme
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'+' | b'-' | b'.'))
        {
            return None;
        }
        tail
    };
    let end = location.find(['/', '?', '#']).unwrap_or(location.len());
    let (netloc, path) = location.split_at(end);
    if netloc.is_empty() || (netloc.contains('[') != netloc.contains(']')) {
        return None;
    }
    Some((netloc, path.split(['?', '#']).next().unwrap_or_default()))
}
