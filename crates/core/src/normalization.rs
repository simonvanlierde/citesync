pub(crate) fn repository_decode(raw: &str, format: &str) -> String {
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

pub(super) fn split_name(name: &str) -> (&str, &str) {
    if let Some((family, given)) = name.split_once(',') {
        return (given.trim(), family.trim());
    }
    name.rsplit_once(' ').unwrap_or(("", name))
}
