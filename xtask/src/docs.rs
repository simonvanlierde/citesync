//! Stage repository guides for Zensical and publish them beside the playground.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use regex::{Captures, Regex};

use crate::{Result, need, read_text, write};

const GITHUB: &str = "https://github.com/simonvanlierde/citesync/blob/main/";
const PLAYGROUND: &str = "https://simonvanlierde.com/citesync/";
/// Zensical and its theme, run from PyPI with a cooldown against fresh releases.
const ZENSICAL: [&str; 7] = [
    "--exclude-newer",
    "1 week",
    "--with",
    "zensical-ui==0.0.41",
    "zensical@0.0.74",
    "build",
    "--strict",
];
const GUIDES: [(&str, &str); 9] = [
    ("README.md", "repository.md"),
    ("playground/README.md", "playground.md"),
    ("CHANGELOG.md", "changelog.md"),
    (".github/CONTRIBUTING.md", "contributing.md"),
    (".github/CODE_OF_CONDUCT.md", "code-of-conduct.md"),
    (".github/SECURITY.md", "security.md"),
    // Keep reference pages the old renderer linked. Pages omits dot-prefixed directories.
    (
        ".github/pull_request_template.md",
        "reference/github/pull_request_template.md",
    ),
    (
        "tests/contracts/contributions/README.md",
        "reference/tests/contracts/contributions/README/index.md",
    ),
    (
        "tests/fixtures/README.md",
        "reference/tests/fixtures/README/index.md",
    ),
];
const IMAGES: [&str; 6] = ["png", "svg", "jpg", "jpeg", "webp", "gif"];
const BADGE_KINDS: [&str; 4] = ["link_open", "link_close", "image", "softbreak"];

static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?P<opening>\]\(<?)(?P<target>[^\s)<>]+)(?P<closing>>?(?:\s+["'][^\n]*?["'])?\))"#,
    )
    .unwrap_or_else(|error| unreachable!("{error}"))
});

/// A URL split as Python's `urllib.parse.urlsplit` splits it.
#[derive(Debug, PartialEq)]
struct Url<'a> {
    scheme: &'a str,
    netloc: &'a str,
    path: &'a str,
    query: &'a str,
    fragment: &'a str,
}

fn split_url(link: &str) -> Url<'_> {
    let (rest, fragment) = link.split_once('#').unwrap_or((link, ""));
    let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (scheme, rest) = match rest.split_once(':') {
        Some((scheme, after))
            if scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) =>
        {
            (scheme, after)
        }
        _ => ("", rest),
    };
    let (netloc, path) = match rest.strip_prefix("//") {
        Some(after) => after.split_at(after.find('/').unwrap_or(after.len())),
        None => ("", rest),
    };
    Url {
        scheme,
        netloc,
        path,
        query,
        fragment,
    }
}

/// Decode %XX escapes, keeping malformed ones as written.
fn unquote(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escape = bytes
            .get(index + 1..index + 3)
            .filter(|_| bytes[index] == b'%')
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        if let Some(byte) = escape {
            decoded.push(byte);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// Resolve `.` and `..` without touching the file system, so Windows paths keep their form.
fn normalize(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normal.pop();
            }
            part => normal.push(part),
        }
    }
    normal
}

fn parts(path: &str) -> Vec<&str> {
    path.split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect()
}

/// The POSIX path from directory `start` to `path`, both relative to one root.
fn relative(path: &str, start: &str) -> String {
    let (path, start) = (parts(path), parts(start));
    let common = path.iter().zip(&start).take_while(|(a, b)| a == b).count();
    let mut result = vec![".."; start.len() - common];
    result.extend(&path[common..]);
    if result.is_empty() {
        ".".to_owned()
    } else {
        result.join("/")
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn posix(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Keep the prior version and duplicate-section slugs of changelog headings.
fn changelog_anchor(text: &str, headings: &mut BTreeSet<String>) -> String {
    let base: String = text
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '_' | ' ' | '-'))
        .map(|c| if c == ' ' { '-' } else { c })
        .collect();
    let mut anchor = base.clone();
    let mut suffix = 1;
    while headings.contains(&anchor) {
        anchor = format!("{base}-{suffix}");
        suffix += 1;
    }
    headings.insert(anchor.clone());
    anchor
}

/// A block of HTML may hold only comments.
fn only_comments(html: &str) -> bool {
    let mut remainder = html.trim();
    while let Some(after) = remainder.strip_prefix("<!--") {
        let Some((_, following)) = after.split_once("-->") else {
            break;
        };
        remainder = following.trim_start();
    }
    remainder.is_empty()
}

/// The text of a paragraph or heading, and which kinds of inline element it holds.
struct Inline {
    start: usize,
    stop: usize,
    heading: bool,
    /// A tight list item's text, which has no paragraph events of its own.
    implicit: bool,
    kinds: BTreeSet<&'static str>,
    text: String,
    images: usize,
}

impl Inline {
    fn new((start, stop): (usize, usize), heading: bool, implicit: bool) -> Self {
        Self {
            start,
            stop,
            heading,
            implicit,
            kinds: BTreeSet::new(),
            text: String::new(),
            images: 0,
        }
    }
}

fn is_inline_tag(tag: &Tag) -> bool {
    matches!(
        tag,
        Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. }
    )
}

fn is_inline_tag_end(tag: TagEnd) -> bool {
    matches!(
        tag,
        TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image
    )
}

/// A guide's lines and what its blocks contribute to the staged page.
struct Blocks {
    lines: Vec<String>,
    description: String,
    headings: BTreeSet<String>,
    is_readme: bool,
    is_changelog: bool,
}

impl Blocks {
    fn blank(&mut self, (start, stop): (usize, usize)) {
        for line in self.lines.iter_mut().take(stop).skip(start) {
            line.clear();
        }
    }

    fn finish(&mut self, block: Option<Inline>) {
        let Some(block) = block else { return };
        if self.is_changelog && block.heading {
            let anchor = changelog_anchor(&block.text, &mut self.headings);
            let line = &mut self.lines[block.start];
            line.truncate(line.trim_end_matches('\n').len());
            line.push_str(&format!(" {{#{anchor}}}\n"));
        }
        if self.is_readme
            && block.kinds.contains("image")
            && block.kinds.iter().all(|kind| BADGE_KINDS.contains(kind))
        {
            self.blank((block.start, block.stop));
        } else if !block.heading && self.description.is_empty() {
            self.description = if block.text.chars().count() <= 160 {
                block.text
            } else {
                let cut: String = block.text.chars().take(157).collect();
                format!(
                    "{}…",
                    cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head)
                )
            };
        }
    }
}

/// Copies the docs tree and repository guides into one Zensical source directory.
pub struct Stage {
    root: PathBuf,
    out: PathBuf,
}

impl Stage {
    pub fn new(root: &Path, out: &Path) -> Result<Self> {
        Ok(Self {
            root: normalize(&std::path::absolute(root)?),
            out: out.to_path_buf(),
        })
    }

    fn name(&self, source: &Path) -> String {
        source
            .strip_prefix(&self.root)
            .map_or_else(|_| source.display().to_string(), posix)
    }

    fn rewrite_link(&self, found: &Captures, source: &Path, destination: &str) -> Result<String> {
        let link = &found["target"];
        let url = split_url(link);
        let target = if link.starts_with(GITHUB) {
            let path = url.path;
            self.root.join(unquote(
                path.strip_prefix("/simonvanlierde/citesync/blob/main/")
                    .unwrap_or(path),
            ))
        } else if link.starts_with(&format!("{PLAYGROUND}docs/")) {
            let route = url
                .path
                .strip_prefix("/citesync/docs/")
                .unwrap_or(url.path)
                .trim_end_matches('/');
            if route.is_empty() {
                self.root.join("docs/README.md")
            } else {
                self.root.join("docs").join(format!("{route}.md"))
            }
        } else if !url.scheme.is_empty()
            || !url.netloc.is_empty()
            || url.path.is_empty()
            || url.path.starts_with('/')
        {
            return Ok(found[0].to_owned());
        } else {
            source
                .parent()
                .unwrap_or(&self.root)
                .join(unquote(url.path))
        };
        let missing = || format!("{} links to missing file {link}", self.name(source));
        let target = normalize(&target);
        let relative_target = target.strip_prefix(&self.root).map_err(|_| missing())?;
        need(target.is_file(), missing())?;
        let relative_target = posix(relative_target);
        let path =
            if let Some((_, guide)) = GUIDES.iter().find(|(name, _)| *name == relative_target) {
                (*guide).to_owned()
            } else if let Some(page) = relative_target
                .strip_prefix("docs/")
                .filter(|_| target.file_name().is_none_or(|name| name != "og-card.html"))
            {
                page.to_owned()
            } else if target.extension().is_some_and(|extension| {
                IMAGES.contains(&extension.to_string_lossy().to_lowercase().as_str())
            }) {
                let path = format!("files/{relative_target}");
                let published = self.out.join(&path);
                if let Some(directory) = published.parent() {
                    std::fs::create_dir_all(directory)?;
                }
                std::fs::copy(&target, &published)?;
                path
            } else {
                let fragment = if url.fragment.is_empty() {
                    String::new()
                } else {
                    format!("#{}", url.fragment)
                };
                return Ok(format!(
                    "{}{GITHUB}{relative_target}{fragment}{}",
                    &found["opening"], &found["closing"]
                ));
            };
        let mut site_link = relative(&path, parent(destination));
        if !url.query.is_empty() {
            site_link = format!("{site_link}?{}", url.query);
        }
        if !url.fragment.is_empty() {
            site_link = format!("{site_link}#{}", url.fragment);
        }
        Ok(format!(
            "{}{site_link}{}",
            &found["opening"], &found["closing"]
        ))
    }

    /// Keep prose in its original file and resolve its links from the published route.
    pub fn stage_guide(&self, source: &Path, destination: &str) -> Result<()> {
        let text = read_text(source)?;
        let lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
        let starts: Vec<usize> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(index, _)| index + 1))
            .collect();
        let line_of = |byte: usize| {
            starts
                .partition_point(|start| *start <= byte)
                .saturating_sub(1)
        };
        let span = |range: &std::ops::Range<usize>| {
            (line_of(range.start), line_of(range.end.max(1) - 1) + 1)
        };
        let is_readme = source == self.root.join("README.md");
        let is_changelog = source == self.root.join("CHANGELOG.md");
        let name = self.name(source);

        let mut protected = BTreeSet::new();
        let mut state = Blocks {
            lines,
            description: String::new(),
            headings: BTreeSet::new(),
            is_readme,
            is_changelog,
        };
        let mut inline: Option<Inline> = None;
        for (event, range) in Parser::new_ext(&text, Options::empty()).into_offset_iter() {
            // markdown-it gives a tight list item's text a hidden paragraph; end it at the next block.
            let block_boundary = match &event {
                Event::Start(tag) => !is_inline_tag(tag),
                Event::End(tag) => !is_inline_tag_end(*tag),
                Event::Rule => true,
                _ => false,
            };
            if block_boundary && inline.as_ref().is_some_and(|block| block.implicit) {
                state.finish(inline.take());
            }
            match event {
                Event::Start(Tag::CodeBlock(_)) => {
                    let (start, stop) = span(&range);
                    protected.extend(start..stop);
                }
                Event::Start(Tag::HtmlBlock) => {
                    need(
                        only_comments(&text[range.clone()]),
                        format!("{name} contains raw HTML"),
                    )?;
                    state.blank(span(&range));
                }
                Event::InlineHtml(_) => {
                    return Err(format!("{name} contains raw inline HTML").into());
                }
                Event::Start(tag @ (Tag::Paragraph | Tag::Heading { .. })) => {
                    inline = Some(Inline::new(
                        span(&range),
                        matches!(tag, Tag::Heading { .. }),
                        false,
                    ));
                }
                Event::End(TagEnd::Paragraph | TagEnd::Heading(_)) => state.finish(inline.take()),
                event => {
                    if block_boundary {
                        continue;
                    }
                    let block =
                        inline.get_or_insert_with(|| Inline::new(span(&range), false, true));
                    block.stop = block.stop.max(span(&range).1);
                    let top = block.images == 0;
                    let kind = match &event {
                        Event::Start(Tag::Image { .. }) => {
                            block.images += 1;
                            "image"
                        }
                        Event::End(TagEnd::Image) => {
                            block.images = block.images.saturating_sub(1);
                            continue;
                        }
                        Event::Text(text) => {
                            block.text.push_str(text);
                            if text.trim().is_empty() {
                                continue;
                            }
                            "text"
                        }
                        Event::Code(code) => {
                            block.text.push_str(code);
                            "code_inline"
                        }
                        Event::SoftBreak => {
                            block.text.push(' ');
                            "softbreak"
                        }
                        Event::Start(Tag::Link { .. }) => "link_open",
                        Event::End(TagEnd::Link) => "link_close",
                        _ => "other",
                    };
                    if top {
                        block.kinds.insert(kind);
                    }
                }
            }
        }
        state.finish(inline.take());
        let Blocks {
            lines, description, ..
        } = state;
        let mut rewritten = String::new();
        for (index, line) in lines.iter().enumerate() {
            if protected.contains(&index) {
                rewritten.push_str(line);
                continue;
            }
            let mut failure = None;
            let line = LINK.replace_all(line, |found: &Captures| {
                self.rewrite_link(found, source, destination)
                    .unwrap_or_else(|error| {
                        failure.get_or_insert(error);
                        String::new()
                    })
            });
            if let Some(error) = failure {
                return Err(error);
            }
            rewritten.push_str(&line);
        }
        let output = self.out.join(destination);
        if let Some(directory) = output.parent() {
            std::fs::create_dir_all(directory)?;
        }
        let frontmatter = if description.is_empty() {
            String::new()
        } else {
            format!(
                "---\ndescription: {}\n---\n\n",
                serde_json::to_string(&description)?
            )
        };
        write(&output, frontmatter + &rewritten)
    }

    /// Give Zensical the guides, aliases and local assets in one clean source tree.
    pub fn prepare(&self) -> Result<()> {
        if self.out.exists() {
            std::fs::remove_dir_all(&self.out)?;
        }
        let docs = self.root.join("docs");
        copy_tree(&docs, &self.out, &|name| {
            !name.ends_with(".md") && name != "og-card.html"
        })?;
        for name in ["og.png", "favicon.svg", "logo.svg", "theme.mjs"] {
            std::fs::copy(
                self.root.join("playground").join(name),
                self.out.join("assets").join(name),
            )?;
        }
        copy_tree(
            &self.root.join("playground/fonts"),
            &self.out.join("assets/fonts"),
            &|_| true,
        )?;
        for source in crate::walk(&docs)? {
            if source
                .extension()
                .is_some_and(|extension| extension == "md")
            {
                self.stage_guide(&source, &posix(source.strip_prefix(&docs)?))?;
            }
        }
        for (source, destination) in GUIDES {
            self.stage_guide(&self.root.join(source), destination)?;
        }
        Ok(())
    }
}

/// Copy a directory tree, keeping only the files whose names `keep` accepts.
fn copy_tree(from: &Path, to: &Path, keep: &dyn Fn(&str) -> bool) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from).map_err(|error| format!("{}: {error}", from.display()))? {
        let entry = entry?;
        let path = entry.path();
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&path, &target, keep)?;
        } else if keep(&entry.file_name().to_string_lossy()) {
            std::fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

/// Build the pinned shared docs theme into the combined Pages artifact.
pub fn build(root: &Path) -> Result<()> {
    Stage::new(root, &root.join("_docs-source"))?.prepare()?;
    let status = Command::new("uvx")
        .args(ZENSICAL)
        .current_dir(root)
        .status()
        .map_err(|error| format!("uvx is required to build the docs: {error}"))?;
    need(
        status.success(),
        format!("zensical build failed ({status})"),
    )?;
    crate::csp::secure_docs(&root.join("site/docs"), root)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn staged(temp: &Path, guide: &str) -> Result<String> {
        std::fs::write(temp.join("guide.md"), guide)?;
        Stage::new(temp, &temp.join("docs"))?.stage_guide(&temp.join("guide.md"), "guide.md")?;
        Ok(std::fs::read_to_string(temp.join("docs/guide.md"))?)
    }

    #[test]
    fn staged_guides_preserve_repository_links_and_legacy_anchors() {
        let temp = tempfile::tempdir().unwrap();
        let root = crate::root();
        Stage::new(&root, temp.path()).unwrap().prepare().unwrap();
        let read = |name: &str| std::fs::read_to_string(temp.path().join(name)).unwrap();
        let home = read("README.md");
        assert!(home.contains("[Playground guide](playground.md)"));
        assert!(home.contains("(repository.md#pre-commit-hook)"));
        assert!(
            temp.path()
                .join("reference/tests/fixtures/README/index.md")
                .exists()
        );
        assert!(temp.path().join("files/playground/og.png").is_file());
        assert!(!read("repository.md").contains("img.shields.io"));
        let changelog = read("changelog.md");
        let source = std::fs::read_to_string(root.join("CHANGELOG.md")).unwrap();
        let released = Regex::new(r"(?m)^## \[0\.7\.0\] - (\S+)").unwrap();
        let released = &released.captures(&source).unwrap()[1];
        assert!(changelog.contains(&format!("{{#070---{released}}}")));
        assert!(changelog.contains("{#added-1}"));
        assert!(!read("rules.md").contains("Edit that file, not this one"));
        assert!(read("playground.md").contains("blob/main/docs/og-card.html"));
        let roadmap = read("roadmap.md");
        assert!(roadmap.contains("## Current release\n"));
        assert!(roadmap.contains("## Path to v1.0\n"));
    }

    #[test]
    fn staging_rejects_missing_links_and_raw_html() {
        let temp = tempfile::tempdir().unwrap();
        let error = staged(temp.path(), "# Guide\n\n[Missing](missing.md)\n").unwrap_err();
        assert!(
            error.to_string().contains("missing file missing.md"),
            "{error}"
        );
        let error = staged(temp.path(), "# Guide\n\n<script>blocked()</script>\n").unwrap_err();
        assert!(error.to_string().contains("raw HTML"), "{error}");
        let error = staged(temp.path(), "# Guide\n\nText <b>bold</b>.\n").unwrap_err();
        assert!(error.to_string().contains("raw inline HTML"), "{error}");
    }

    #[test]
    fn staging_strips_multiline_comments_and_rejects_html_between_comments() {
        let temp = tempfile::tempdir().unwrap();
        let output = staged(
            temp.path(),
            "# Guide\n\n<!-- Internal\neditorial notes -->\n\nPublic text.\n",
        )
        .unwrap();
        assert!(output.contains("Public text."));
        assert!(output.contains("description: \"Public text.\""));
        assert!(!output.contains("editorial notes"));
        let error = staged(
            temp.path(),
            "# Guide\n\n<!-- A --><aside>Unexpected</aside><!-- B -->\n",
        )
        .unwrap_err();
        assert!(error.to_string().contains("raw HTML"), "{error}");
    }

    #[test]
    fn staging_rewrites_links_outside_code() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("other.txt"), "x").unwrap();
        let output = staged(
            temp.path(),
            "Read [other](other.txt#top) and [web](https://example.org/).\n\n```md\n[kept](missing.md)\n```\n",
        )
        .unwrap();
        assert!(
            output.contains(&format!("[other]({GITHUB}other.txt#top)")),
            "{output}"
        );
        assert!(output.contains("[web](https://example.org/)"));
        assert!(output.contains("[kept](missing.md)"));
    }

    #[test]
    fn urls_split_and_relative_paths_match_python() {
        assert_eq!(
            split_url("https://host/a/b?q=1#f"),
            Url {
                scheme: "https",
                netloc: "host",
                path: "/a/b",
                query: "q=1",
                fragment: "f"
            }
        );
        assert_eq!(split_url("../x.md#y").path, "../x.md");
        assert_eq!(split_url("mailto:a@example.org").scheme, "mailto");
        assert_eq!(unquote("a%20b%2"), "a b%2");
        assert_eq!(
            relative("files/a.png", "reference/github"),
            "../../files/a.png"
        );
        assert_eq!(relative("rules.md", ""), "rules.md");
        assert_eq!(relative("decisions/index.md", "decisions"), "index.md");
    }

    #[test]
    fn long_descriptions_end_at_a_word() {
        let temp = tempfile::tempdir().unwrap();
        let output = staged(temp.path(), &format!("{}\n", "word ".repeat(40))).unwrap();
        let description = output.lines().nth(1).unwrap();
        // The first 157 characters end inside the 32nd word, so 31 words stay.
        let expected = format!("{}…", ["word"; 31].join(" "));
        assert_eq!(description, format!("description: \"{expected}\""));
    }
}
