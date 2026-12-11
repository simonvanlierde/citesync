//! Apply the site policy to Zensical pages and reject unexpected inline scripts.

use std::collections::BTreeSet;
use std::path::Path;

use base64::Engine;
use regex::{Captures, Regex};
use sha2::{Digest, Sha256};

use crate::{Result, read_text, write};

// Zensical's pinned search interface inserts this stylesheet at runtime.
const SEARCH_STYLE: &str = "sha256-NwSx/R2V/U4jnW0Tq5pQ53Y/rzPVJ4dqE7D6UTA/J1k=";
const CHARSET: &str = r#"<meta charset="utf-8">"#;
const ROADMAP_ANCHORS: [(&str, &str); 6] = [
    ("before-06", "current-release"),
    ("where-citesync-is-now-v080", "current-release"),
    ("where-citesync-is-now-v090", "current-release"),
    ("after-06", "path-to-v10"),
    ("next", "path-to-v10"),
    ("not-planned", "design-boundaries"),
];

/// Find `needle` in `haystack` from `from`, ignoring ASCII case.
fn find_ignore_case(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    let needle = needle.as_bytes();
    haystack.as_bytes()[from..]
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
        .map(|position| position + from)
}

/// The end of a start tag that begins at `start`, past quoted attribute values.
fn tag_end(html: &str, start: usize) -> Option<usize> {
    let mut quote = None;
    for (offset, character) in html[start..].char_indices() {
        match (quote, character) {
            (Some(open), _) if character == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(character),
            (None, '>') => return Some(start + offset),
            _ => {}
        }
    }
    None
}

/// Lower-case attribute names mapped to their values, from the inside of a start tag.
fn attributes(tag: &str) -> Vec<(String, String)> {
    let pattern = Regex::new(r#"([^\s"'>/=]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?"#).ok();
    pattern.map_or_else(Vec::new, |pattern| {
        pattern
            .captures_iter(tag)
            .map(|found| {
                let value = [2, 3, 4]
                    .into_iter()
                    .find_map(|group| found.get(group))
                    .map_or("", |value| value.as_str());
                (found[1].to_ascii_lowercase(), value.to_owned())
            })
            .collect()
    })
}

/// Hash the exact text of each inline script as it appears in the final page.
pub fn script_hashes(html: &str) -> BTreeSet<String> {
    let mut digests = BTreeSet::new();
    let mut position = 0;
    while let Some(open) = html[position..].find('<').map(|offset| offset + position) {
        let rest = &html[open..];
        if rest.starts_with("<!--") {
            position = rest.find("-->").map_or(html.len(), |end| open + end + 3);
            continue;
        }
        let is_script = rest.len() > 7
            && rest.as_bytes()[1..7].eq_ignore_ascii_case(b"script")
            && matches!(
                rest.as_bytes()[7],
                b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' | b'/' | b'>'
            );
        if !is_script {
            position = open + 1;
            continue;
        }
        let Some(end) = tag_end(html, open) else {
            break;
        };
        let tag = &html[open + 7..end];
        let attributes = attributes(tag);
        let media_type = attributes
            .iter()
            .find(|(name, _)| name == "type")
            .map(|(_, value)| value.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let inline = !attributes.iter().any(|(name, _)| name == "src")
            && !matches!(
                media_type.as_str(),
                "application/json" | "application/ld+json"
            );
        // A self-closing script tag has no content and does not open a raw-text element.
        let (content, after) = if tag.ends_with('/') {
            ("", end + 1)
        } else {
            let mut from = end + 1;
            let close = loop {
                let Some(found) = find_ignore_case(html, "</script", from) else {
                    break html.len();
                };
                if matches!(
                    html.as_bytes().get(found + 8),
                    None | Some(b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' | b'/' | b'>')
                ) {
                    break found;
                }
                from = found + 1;
            };
            (&html[end + 1..close], close)
        };
        if inline {
            let digest = Sha256::digest(content.as_bytes());
            digests.insert(format!(
                "sha256-{}",
                base64::engine::general_purpose::STANDARD.encode(digest)
            ));
        }
        position = after;
    }
    digests
}

fn python_list(items: &BTreeSet<String>) -> String {
    let quoted: Vec<String> = items.iter().map(|item| format!("'{item}'")).collect();
    format!("[{}]", quoted.join(", "))
}

/// Put the CSP before executable resources and keep static site links site-relative.
pub fn secure_docs(site: &Path, root: &Path) -> Result<()> {
    let version = crate::cargo_version(root)?;
    let footer = read_text(&root.join("playground/footer.html"))?.replace("{version}", &version);
    let pinned: BTreeSet<String> = read_text(&root.join("playground/docs-script-hashes.txt"))?
        .lines()
        .map(str::to_owned)
        .collect();
    let link = Regex::new(r#"(<a\b[^>]*\shref=")https://simonvanlierde\.com/citesync/(api/)?"#)?;
    let release = Regex::new(r#"<h2 id="070---([\d-]+)">"#)?;
    let base = site.parent().unwrap_or(site);
    let mut observed = BTreeSet::new();
    for page in crate::walk(site)? {
        if page.extension().is_none_or(|extension| extension != "html") {
            continue;
        }
        let relative = page
            .strip_prefix(site)?
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let depth = page
            .parent()
            .unwrap_or(base)
            .strip_prefix(base)?
            .components()
            .count();
        let prefix = "../".repeat(depth);
        let mut html = read_text(&page)?.replace("CITESYNC_COLOPHON", &footer);
        html = link
            .replace_all(&html, |found: &Captures| {
                // API links leave the static site, so they stay absolute.
                if found.get(2).is_some() {
                    found[0].to_owned()
                } else {
                    format!("{}{prefix}", &found[1])
                }
            })
            .into_owned();
        html = html.replace(r#" style="text-align: right;""#, r#" class="align-right""#);
        if relative == "roadmap/index.html" {
            for (old, current) in ROADMAP_ANCHORS {
                let heading = format!(r#"<h2 id="{current}">"#);
                html = html.replace(&heading, &format!(r#"<span id="{old}"></span>{heading}"#));
            }
        }
        if relative == "changelog/index.html" {
            // The live changelog linked 0.7.0 under this date before the release date was set.
            html = release
                .replace_all(&html, |found: &Captures| {
                    if &found[1] == "2026-11-20" {
                        found[0].to_owned()
                    } else {
                        format!(r#"<span id="070---2026-11-20"></span>{}"#, &found[0])
                    }
                })
                .into_owned();
        }
        let hashes = script_hashes(&html);
        let scripts: Vec<String> = hashes.iter().map(|digest| format!("'{digest}'")).collect();
        let policy = [
            "default-src 'none'".to_owned(),
            format!("script-src 'self' 'wasm-unsafe-eval' {}", scripts.join(" ")),
            format!("style-src 'self' '{SEARCH_STYLE}'"),
            "img-src 'self' data:".to_owned(),
            "font-src 'self'".to_owned(),
            "connect-src 'self'".to_owned(),
            "worker-src 'self'".to_owned(),
            "base-uri 'none'".to_owned(),
            "form-action 'none'".to_owned(),
        ]
        .join("; ");
        observed.extend(hashes);
        crate::need(
            html.contains(CHARSET),
            format!("{relative} has no UTF-8 charset declaration"),
        )?;
        let tag = format!(r#"<meta http-equiv="Content-Security-Policy" content="{policy}">"#);
        html = html.replacen(CHARSET, &format!("{CHARSET}\n      {tag}"), 1);
        write(&page, html)?;
    }
    crate::need(
        pinned == observed,
        format!(
            "Review changes to docs scripts. New hashes: {}. Removed: {}",
            python_list(&observed.difference(&pinned).cloned().collect()),
            python_list(&pinned.difference(&observed).cloned().collect()),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site_root(temp: &Path, page: &str, html: &str) -> std::path::PathBuf {
        let path = temp.join("site/docs").join(page);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::create_dir_all(temp.join("playground")).unwrap();
        std::fs::create_dir_all(temp.join("crates/cli")).unwrap();
        std::fs::write(temp.join("playground/footer.html"), "citesync {version}").unwrap();
        std::fs::write(temp.join("playground/docs-script-hashes.txt"), "").unwrap();
        std::fs::write(
            temp.join("crates/cli/Cargo.toml"),
            "[package]\nversion = \"0.7.0\"\n",
        )
        .unwrap();
        std::fs::write(&path, html).unwrap();
        path
    }

    #[test]
    fn policy_pins_inline_scripts_and_preserves_canonical_links() {
        let temp = tempfile::tempdir().unwrap();
        let html = concat!(
            r#"<body><meta charset="utf-8">"#,
            r#"<link rel="canonical" href="https://simonvanlierde.com/citesync/docs/config/">"#,
            r#"<a href="https://simonvanlierde.com/citesync/">Playground</a>"#,
            r#"<a class="x" href="https://simonvanlierde.com/citesync/api/v1">API</a>"#,
            r#"<SCRIPT>first()</SCRIPT><script src="bundle.js"></script><script type="application/json">{}</script>"#,
            "<!-- <script>commented()</script> -->",
            "CITESYNC_COLOPHON</body>",
        );
        let page = site_root(temp.path(), "config/index.html", html);
        let site = temp.path().join("site/docs");
        let error = secure_docs(&site, temp.path()).unwrap_err().to_string();
        assert!(error.contains("Review changes to docs scripts"), "{error}");
        std::fs::write(&page, html).unwrap();
        let hashes = script_hashes(html);
        assert_eq!(hashes.len(), 1);
        let digest = hashes.first().unwrap();
        std::fs::write(
            temp.path().join("playground/docs-script-hashes.txt"),
            format!("{digest}\n"),
        )
        .unwrap();
        secure_docs(&site, temp.path()).unwrap();
        let output = std::fs::read_to_string(&page).unwrap();
        assert!(output.contains(&format!("'{digest}'")));
        assert!(output.find("Content-Security-Policy") < output.find("<SCRIPT>"));
        assert!(output.contains(r#"href="https://simonvanlierde.com/citesync/docs/config/""#));
        assert!(output.contains(r#"<a href="../../">Playground</a>"#));
        assert!(output.contains(r#"href="https://simonvanlierde.com/citesync/api/v1""#));
        assert!(output.contains("citesync 0.7.0"));
        assert!(!output.contains("unsafe-inline"));
    }

    #[test]
    fn script_hashes_match_the_text_between_the_tags() {
        // sha256 of "first()", as `printf 'first()' | openssl dgst -sha256 -binary | base64` prints it.
        let expected = "sha256-fDYmfWjvur9AxjhDbjHe6RvExc05MbXhhrbgz2vvy/A=";
        let hashes = script_hashes(r#"<script data-x='a>b'>first()</script ><script/>"#);
        assert!(hashes.contains(expected), "{hashes:?}");
        assert_eq!(
            hashes.len(),
            2,
            "the self-closing tag hashes the empty text"
        );
    }

    #[test]
    fn policy_keeps_old_roadmap_heading_anchors() {
        let temp = tempfile::tempdir().unwrap();
        let page = site_root(
            temp.path(),
            "roadmap/index.html",
            concat!(
                r#"<meta charset="utf-8"><h2 id="current-release">Current release</h2>"#,
                r#"<h2 id="path-to-v10">Path to v1.0</h2><h2 id="design-boundaries">Design boundaries</h2>"#,
            ),
        );
        secure_docs(&temp.path().join("site/docs"), temp.path()).unwrap();
        let output = std::fs::read_to_string(page).unwrap();
        for anchor in [
            "before-06",
            "where-citesync-is-now-v080",
            "where-citesync-is-now-v090",
            "after-06",
            "next",
        ] {
            assert!(
                output.contains(&format!(r#"<span id="{anchor}"></span>"#)),
                "{anchor}"
            );
        }
        assert!(output.contains(r#"id="not-planned"></span><h2 id="design-boundaries">"#));
    }

    #[test]
    fn policy_keeps_the_published_changelog_anchor() {
        let temp = tempfile::tempdir().unwrap();
        let page = site_root(
            temp.path(),
            "changelog/index.html",
            r#"<meta charset="utf-8"><h2 id="070---2026-11-30">[0.7.0] - 2026-11-30</h2><h2 id="070---2026-11-20">x</h2>"#,
        );
        secure_docs(&temp.path().join("site/docs"), temp.path()).unwrap();
        let output = std::fs::read_to_string(page).unwrap();
        assert!(
            output.contains(r#"<span id="070---2026-11-20"></span><h2 id="070---2026-11-30">"#)
        );
        assert_eq!(output.matches(r#"<span id="070---2026-11-20">"#).count(), 1);
    }
}
