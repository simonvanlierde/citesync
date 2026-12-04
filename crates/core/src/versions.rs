//! Compare versions as PEP 440, with exact text for citations outside that grammar.

use pep440_rs::{PrereleaseKind, Version};
use std::fmt::Write as _;

fn trimmed(raw: &str) -> &str {
    // Python treats these four information separators as whitespace as well.
    raw.trim_matches(|ch: char| ch.is_whitespace() || matches!(ch, '\u{001c}'..='\u{001f}'))
}

/// Compare normalized PEP 440 versions, or exact trimmed text when neither parses.
pub fn equivalent(left: &str, right: &str) -> bool {
    let (left, right) = (trimmed(left), trimmed(right));
    left == right
        || left
            .parse::<Version>()
            .ok()
            .zip(right.parse::<Version>().ok())
            .is_some_and(|(left, right)| left == right)
}

/// Encode a version for a PEP 621 manifest.
pub fn encode_pep440(raw: &str) -> Result<String, String> {
    trimmed(raw)
        .parse::<Version>()
        .map(|version| version.to_string())
        .map_err(|_| format!("{raw} is not a PEP 440 version"))
}

/// Encode a PEP 440 version in the SemVer spelling used by Cargo and npm.
///
/// Epochs, post releases, and releases with more than three segments have no
/// spelling in this conversion.
pub fn encode_semver(raw: &str) -> Result<String, String> {
    let unsupported = || format!("semver has no spelling for {raw}");
    let version = trimmed(raw).parse::<Version>().map_err(|_| unsupported())?;
    if version.epoch() != 0 || version.post().is_some() || version.release().len() > 3 {
        return Err(unsupported());
    }

    let mut release = [0; 3];
    for (out, segment) in release.iter_mut().zip(version.release()) {
        *out = *segment;
    }
    let [major, minor, patch] = release;
    let mut output = format!("{major}.{minor}.{patch}");
    if let Some(pre) = version.pre() {
        let tag = match pre.kind {
            PrereleaseKind::Alpha => "alpha",
            PrereleaseKind::Beta => "beta",
            PrereleaseKind::Rc => "rc",
        };
        let _ = write!(output, "-{tag}.{}", pre.number);
    }
    if let Some(dev) = version.dev() {
        let separator = if version.pre().is_some() { '.' } else { '-' };
        let _ = write!(output, "{separator}dev.{dev}");
    }
    for (index, segment) in version.local().iter().enumerate() {
        let separator = if index == 0 { '+' } else { '.' };
        let _ = write!(output, "{separator}{segment}");
    }
    Ok(output)
}

/// Typst registries accept a numeric major, minor and patch without suffixes.
pub fn encode_typst(raw: &str) -> Result<String, String> {
    let encoded = encode_semver(raw)?;
    if encoded.contains(['-', '+']) {
        return Err(format!(
            "Typst package versions are major.minor.patch only, not {encoded}"
        ));
    }
    Ok(encoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_like_the_python_codecs_fixtures() {
        for (left, right, expected) in [
            ("v1.2.3", "1.2.3", true),
            ("1.0", "1.0.0", true),
            ("1.0.0-dev.1", "1.0.0.dev1", true),
            ("0.3.1-rc.1", "0.3.1rc1", true),
            ("1.0.0-beta", "1.0.0b0", true),
            (" 1.2.3 ", "1.2.3", true),
            ("\u{001c}1.2.3\u{001f}", "1.2.3", true),
            (" unreleased ", "unreleased", true),
            ("unreleased", "1.0", false),
            ("Unreleased", "unreleased", false),
            ("1.2.3", "1.2.4", false),
            ("0a1\u{0660}", "0a10", false),
            ("1.0.0.post1", "1.0-1", true),
            ("0!1.0", "1.0", true),
            ("1.0+build.05", "1.0+build.5", true),
            ("1.0+build", "1.0", false),
            ("1.0-rc.2.dev.3", "1.0rc2.dev3", true),
        ] {
            assert_eq!(equivalent(left, right), expected, "{left:?} vs {right:?}");
        }
    }

    #[test]
    fn encodes_pep_and_semver_manifest_spellings() -> Result<(), String> {
        for (raw, pep, semver) in [
            ("v1.2.3", "1.2.3", "1.2.3"),
            ("1", "1", "1.0.0"),
            ("1.0", "1.0", "1.0.0"),
            ("v1.2rc1", "1.2rc1", "1.2.0-rc.1"),
            ("1.0.dev3", "1.0.dev3", "1.0.0-dev.3"),
            ("1.2.3.dev0", "1.2.3.dev0", "1.2.3-dev.0"),
            (
                "2.0.0-alpha.3+build.5",
                "2.0.0a3+build.5",
                "2.0.0-alpha.3+build.5",
            ),
            ("1.0.0-beta", "1.0.0b0", "1.0.0-beta.0"),
            (
                "1.0rc2.dev03+build-01",
                "1.0rc2.dev3+build.1",
                "1.0.0-rc.2.dev.3+build.1",
            ),
            ("0!01.02", "1.2", "1.2.0"),
        ] {
            assert_eq!(encode_pep440(raw)?, pep, "{raw}");
            assert_eq!(encode_semver(raw)?, semver, "{raw}");
            assert!(equivalent(semver, raw), "{raw}");
        }
        Ok(())
    }

    #[test]
    fn refuses_versions_without_a_manifest_spelling() {
        for version in ["1.2.3.post1", "2!1.0", "1.2.3.4", "unreleased"] {
            assert_eq!(
                encode_semver(version),
                Err(format!("semver has no spelling for {version}"))
            );
        }
        assert_eq!(
            encode_pep440("unreleased"),
            Err("unreleased is not a PEP 440 version".into())
        );
        assert_eq!(encode_pep440("v2!1.0-1"), Ok("2!1.0.post1".into()));
    }
}
