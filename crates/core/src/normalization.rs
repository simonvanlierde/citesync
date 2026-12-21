use std::collections::HashSet;
use std::sync::LazyLock;

use serde::Deserialize;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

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

/// The particle, suffix and given-name-end words of CRediT Matrix's shared name rules.
#[derive(Default, Deserialize)]
struct NameParts {
    particles: HashSet<String>,
    suffixes: HashSet<String>,
    given_name_ends: HashSet<String>,
}

/// Read from the vendored corpus, pinned in `src/citesync/NAMES_SOURCE`; the tests fail on a bad file.
static NAME_PARTS: LazyLock<NameParts> = LazyLock::new(|| {
    #[derive(Deserialize)]
    struct Corpus {
        name_parts: NameParts,
    }
    serde_json::from_str::<Corpus>(include_str!("../../../src/citesync/shared-names.json"))
        .map(|corpus| corpus.name_parts)
        .unwrap_or_default()
});

fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn without_marks(word: &str) -> String {
    word.nfd().filter(|&ch| !is_combining_mark(ch)).collect()
}

fn is_suffix(word: &str) -> bool {
    let word = without_marks(word).to_lowercase();
    NAME_PARTS
        .suffixes
        .contains(word.strip_suffix('.').unwrap_or(&word))
}

fn is_initial(word: &str) -> bool {
    let letters = without_marks(word.strip_suffix('.').unwrap_or(word));
    let mut chars = letters.chars();
    chars.next().is_some_and(char::is_alphabetic) && chars.next().is_none()
}

fn is_particle(word: &str) -> bool {
    NAME_PARTS
        .particles
        .contains(&word.to_lowercase().replace(['\u{2019}', '\u{2bc}'], "'"))
}

/// Python's `str.isupper`: some letter has case and none is lowercase.
fn is_upper(text: &str) -> bool {
    text.chars().any(char::is_uppercase) && !text.chars().any(char::is_lowercase)
}

fn is_lower(text: &str) -> bool {
    text.chars().any(char::is_lowercase) && !text.chars().any(char::is_uppercase)
}

/// Whether a word is a name particle ("van") or a generational suffix ("Jr.").
pub(super) fn is_name_part(word: &str) -> bool {
    is_particle(word) || is_suffix(word)
}

/// `(given, family)` from `"Family, Given"` or `"Family, Given, Jr."`.
pub(super) fn comma_name(text: &str) -> Option<(String, String)> {
    let parts: Vec<_> = text.split(',').map(clean).collect();
    match parts.as_slice() {
        [family, given, suffix] if !family.is_empty() && !given.is_empty() && is_suffix(suffix) => {
            Some((given.clone(), format!("{family} {suffix}")))
        }
        [family, given] if !family.is_empty() && !given.is_empty() && !is_suffix(given) => {
            Some((given.clone(), family.clone()))
        }
        _ => None,
    }
}

/// `(given, family)` from Zenodo's `"Family, Given"`; without a comma, `None`.
///
/// A comma the family-first form does not explain leaves the text after the first comma as the given name.
pub(super) fn zenodo_name(text: &str) -> Option<(String, String)> {
    let (family, given) = text.split_once(',')?;
    Some(comma_name(text).unwrap_or_else(|| (clean(given), clean(family))))
}

/// A CodeMeta person's missing given or family name, read from the whole words of `name`.
///
/// Words compare in NFC with case kept. When `name` starts with `given`, the other words are the family
/// name. When it ends with `family`, the words before are the given name; failing that, when it starts
/// with `family` (family first), the words after are. Otherwise the part stays missing. Both parts, or
/// neither, come back unchanged.
pub(super) fn complete_name_parts(
    name: &str,
    given: Option<String>,
    family: Option<String>,
) -> (Option<String>, Option<String>) {
    let nfc = |text: &str| text.nfc().collect::<String>();
    let name = nfc(name);
    let words: Vec<_> = name.split_whitespace().collect();
    let rest = |words: &[&str]| Some(words.join(" ")).filter(|text| !text.is_empty());
    match (given, family) {
        (Some(given), None) => {
            let part = nfc(&given);
            let part: Vec<_> = part.split_whitespace().collect();
            let family = words.strip_prefix(part.as_slice()).and_then(rest);
            (Some(given), family)
        }
        (None, Some(family)) => {
            let part = nfc(&family);
            let part: Vec<_> = part.split_whitespace().collect();
            let given = words
                .strip_suffix(part.as_slice())
                .or_else(|| words.strip_prefix(part.as_slice()))
                .and_then(rest);
            (given, Some(family))
        }
        parts => parts,
    }
}

/// The words of `name` before `given` when `name` ends with it, compared in NFC: a family-first name.
pub(super) fn family_before(name: &str, given: &str) -> Option<String> {
    let (name, given): (String, String) = (name.nfc().collect(), given.nfc().collect());
    let words: Vec<_> = name.split_whitespace().collect();
    let part: Vec<_> = given.split_whitespace().collect();
    words
        .strip_suffix(part.as_slice())
        .filter(|family| !family.is_empty())
        .map(|family| family.join(" "))
}

/// The given and family names a file that keeps them apart writes, as 0.10.0's `init` did.
///
/// With neither part, `name` is split, unless [`keeps_whole`] holds: then it is the family name. With only a given name, the words of `name` before it are the
/// family name (family first, "Hua Luogeng"). When the parts do not identify a split of `name`, the
/// whole name is the family name. A stated part is never replaced by a guess.
pub(super) fn writable_name(
    given: Option<&str>,
    family: Option<&str>,
    name: Option<&str>,
    organization: bool,
) -> (Option<String>, Option<String>) {
    let owned = |part: Option<&str>| part.map(str::to_owned);
    let (given, family) = match (given, family, name) {
        (_, Some(_), _) | (_, None, None) => (owned(given), owned(family)),
        (None, None, Some(name)) if keeps_whole(name, organization) => (None, owned(Some(name))),
        (Some(given), None, Some(name)) => (owned(Some(given)), family_before(name, given)),
        (None, None, Some(name)) => {
            let (given, family) = split_name(name);
            let part = |text: String| Some(text).filter(|text| !text.is_empty());
            (part(given), part(family))
        }
    };
    let key = |text: &str| -> String { clean(text).nfc().flat_map(char::to_lowercase).collect() };
    match name {
        Some(name)
            if (given.is_none() || family.is_none())
                && given
                    .as_deref()
                    .or(family.as_deref())
                    .is_none_or(|part| key(part) != key(name)) =>
        {
            (None, Some(name.to_owned()))
        }
        _ => (given, family),
    }
}

/// Whether every writer keeps a one-string name whole: an organization's, or one that reads as a
/// group ("The Rust Project Developers").
pub(super) fn keeps_whole(name: &str, organization: bool) -> bool {
    organization || is_group_name(name)
}

/// Whether a one-string name reads as a group.
///
/// "AI" matches only in capitals, so the family name Ai still splits. A group without one of these
/// last words ("Hugging Face") still splits: no source can tell.
fn is_group_name(name: &str) -> bool {
    name.split_whitespace().last().is_some_and(is_group_word)
}

/// Whether a `comma_name` split reads as a person: no group word on either side and no academic degree
/// or generational suffix in the given name, so "University of California, Berkeley" and
/// "Ada Example, PhD" stay whole.
pub(super) fn comma_split_is_person(given: &str, family: &str) -> bool {
    let degree = |word: &str| {
        matches!(
            word.replace('.', "").to_lowercase().as_str(),
            "ba" | "bsc"
                | "dphil"
                | "dsc"
                | "jd"
                | "llm"
                | "ma"
                | "mba"
                | "md"
                | "mphil"
                | "msc"
                | "phd"
        )
    };
    !given
        .split_whitespace()
        .any(|word| degree(word) || is_suffix(word))
        && !format!("{given} {family}")
            .split_whitespace()
            .any(is_group_word)
}

fn is_group_word(word: &str) -> bool {
    word == "AI"
        || matches!(
            word.to_ascii_lowercase().as_str(),
            "alliance"
                | "association"
                | "brain"
                | "center"
                | "centre"
                | "collaboration"
                | "committee"
                | "community"
                | "consortium"
                | "contributors"
                | "council"
                | "developers"
                | "experiment"
                | "foundation"
                | "group"
                | "inc"
                | "inc."
                | "initiative"
                | "institute"
                | "lab"
                | "laboratory"
                | "labs"
                | "llc"
                | "ltd"
                | "ltd."
                | "network"
                | "observatory"
                | "project"
                | "research"
                | "society"
                | "survey"
                | "team"
                | "university"
        )
}

/// The given and family names of a one-string name, given first; given is empty for one word.
///
/// The name is given first, or family first as `"Family, Given"`. A generational suffix stays with the
/// family. A lowercase particle can start a compound family name; in an all-caps name, uppercase
/// particles can too. The rule skips given-name endings and initials.
pub(super) fn split_name(name: &str) -> (String, String) {
    if let Some(split) = comma_name(name) {
        return split;
    }
    // Commas the family-first form does not explain ("Carberry, Jr.") separate words.
    let spaced = name.replace(',', " ");
    let words: Vec<_> = spaced.split_whitespace().collect();
    let end = if words.len() > 2 && words.last().is_some_and(|word| is_suffix(word)) {
        words.len() - 1
    } else {
        words.len()
    };
    let mut start = end.saturating_sub(1);
    if let Some(lead) = end.checked_sub(3).filter(|&lead| lead >= 1)
        && is_particle(words[lead])
        && (is_lower(words[lead]) || is_upper(name))
        && !NAME_PARTS
            .given_name_ends
            .contains(&without_marks(words[lead + 1]).to_lowercase())
        && !words[lead + 1..end].iter().any(|word| is_initial(word))
    {
        start = lead;
    }
    while start > 1 && is_particle(words[start - 1]) {
        start -= 1;
    }
    (words[..start].join(" "), words[start..].join(" "))
}

#[cfg(test)]
mod tests {
    use super::{split_name, zenodo_name};
    use serde_json::Value;
    use sha2::{Digest, Sha256};

    const PIN: &str = include_str!("../../../src/citesync/NAMES_SOURCE");
    const CORPUS: &str = include_str!("../../../src/citesync/shared-names.json");

    #[test]
    fn the_corpus_matches_its_pin() {
        let pinned = PIN
            .lines()
            .find_map(|line| line.strip_prefix("sha256 "))
            .and_then(|line| line.split(' ').next());
        assert_eq!(
            pinned,
            Some(
                Sha256::digest(CORPUS)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
                    .as_str()
            )
        );
    }

    fn csl_split(case: &Value) -> (String, String) {
        let csl = &case["csl"];
        let family = [
            "dropping-particle",
            "non-dropping-particle",
            "family",
            "suffix",
        ]
        .iter()
        .filter_map(|key| csl[*key].as_str())
        .collect::<Vec<_>>()
        .join(" ");
        (csl["given"].as_str().unwrap_or_default().into(), family)
    }

    /// Every shared display split, the v0.10.0 edge cases and the inverted forms, with every miss reported at once.
    #[test]
    fn splits_the_shared_corpus_and_the_edge_cases() -> Result<(), serde_json::Error> {
        let corpus: Value = serde_json::from_str(CORPUS)?;
        let mut cases: Vec<(String, (String, String))> = corpus["display_splits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|case| case["ambiguous"] != true)
            .map(|case| {
                (
                    case["display"].as_str().unwrap_or_default().into(),
                    csl_split(case),
                )
            })
            .collect();
        assert!(cases.len() >= 19, "the corpus lost its display splits");
        for (name, given, family) in [
            ("", "", ""),
            ("Cher", "", "Cher"),
            ("Jacobus van\u{2019}t Hoff", "Jacobus", "van\u{2019}t Hoff"),
            ("John Jr.", "John", "Jr."),
            ("Martin Luther King III", "Martin Luther", "King III"),
            ("John Smith Jr", "John", "Smith Jr"),
            (
                "Josiah da Silva J\u{fa}nior",
                "Josiah",
                "da Silva J\u{fa}nior",
            ),
            ("Josiah de Sousa Carberry", "Josiah", "de Sousa Carberry"),
            (
                "Maria de Fa\u{301}tima Carberry",
                "Maria de Fa\u{301}tima",
                "Carberry",
            ),
            ("Josiah de C. Carberry", "Josiah de C.", "Carberry"),
            ("Josiah de Carberry C.", "Josiah de Carberry", "C."),
            (
                "van der Waals, Johannes Diderik",
                "Johannes Diderik",
                "van der Waals",
            ),
            ("Maria da Luz Carberry", "Maria da Luz", "Carberry"),
            ("Antonie VAN Leeuwenhoek", "Antonie", "VAN Leeuwenhoek"),
            ("Carberry Jr., Josiah", "Josiah", "Carberry Jr."),
            ("Josiah Carberry, Jr.", "Josiah", "Carberry Jr."),
            ("Jacobus van\u{2bc}t Hoff", "Jacobus", "van\u{2bc}t Hoff"),
            ("Carberry, Jr.", "Carberry", "Jr."),
            (", Josiah", "", "Josiah"),
            ("Carberry,", "", "Carberry"),
            ("Simon van Lierde", "Simon", "van Lierde"),
            ("Vincent van  Gogh", "Vincent", "van Gogh"),
            ("van Gogh", "van", "Gogh"),
            ("J. de Sousa Carberry", "J.", "de Sousa Carberry"),
            ("Carberry, Josiah, Quincy", "Carberry Josiah", "Quincy"),
            (", Josiah, Jr.", "Josiah", "Jr."),
            ("Carberry, , Jr.", "Carberry", "Jr."),
        ] {
            cases.push((name.into(), (given.into(), family.into())));
        }
        for given in ["Josiah Quincy", "Ada", "Eve"] {
            for family in ["Carberry Lane", "van der Waals", "Garc\u{ed}a"] {
                for suffix in ["Jr.", "J\u{fa}nior", "III"] {
                    for gap in ["", " ", "\t"] {
                        let parts = (given.to_owned(), family.to_owned());
                        cases.push((format!("{family},{gap}{given}"), parts));
                        let parts = (given.to_owned(), format!("{family} {suffix}"));
                        cases.push((format!("{family},{gap}{given},{gap}{suffix}"), parts));
                    }
                }
            }
        }
        let wrong: Vec<_> = cases
            .iter()
            .filter(|(name, parts)| split_name(name) != *parts)
            .map(|(name, parts)| format!("{name:?}: {:?}, expected {parts:?}", split_name(name)))
            .collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        Ok(())
    }

    #[test]
    fn zenodo_reads_comma_names_as_split_does() -> Result<(), serde_json::Error> {
        let corpus: Value = serde_json::from_str(CORPUS)?;
        let commas: Vec<_> = corpus["display_splits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|case| {
                case["display"]
                    .as_str()
                    .is_some_and(|name| name.contains(','))
            })
            .collect();
        assert!(!commas.is_empty());
        for case in commas {
            let display = case["display"].as_str().unwrap_or_default();
            assert_eq!(zenodo_name(display), Some(csl_split(case)), "{display}");
        }
        Ok(())
    }
}
