//! The metadata filenames citesync knows. Every other list of them, in core, the Worker, the
//! OpenAPI document and the Playground, is checked against [`FORMATS`] by the tests below.

pub struct Format {
    /// The filename users give, in its usual case.
    pub name: &'static str,
    /// Other filenames read the same way but never offered to users.
    pub aliases: &'static [&'static str],
    /// The mapping format id, or `None` for a format citesync knows but cannot read.
    pub id: Option<&'static str>,
    /// A package manifest: its name and description are not compared with citation metadata.
    pub manifest: bool,
    /// Offered to users (filename hints, project discovery). arXiv records only come from cite.
    pub public: bool,
}

const fn read(name: &'static str, id: &'static str) -> Format {
    Format {
        name,
        aliases: &[],
        id: Some(id),
        manifest: false,
        public: true,
    }
}

const fn manifest(name: &'static str, id: &'static str) -> Format {
    Format {
        manifest: true,
        ..read(name, id)
    }
}

const fn known(name: &'static str) -> Format {
    Format {
        name,
        aliases: &[],
        id: None,
        manifest: false,
        public: true,
    }
}

pub const CFF: &str = "cff-1.2.0";

pub const FORMATS: &[Format] = &[
    Format {
        aliases: &["citation.cff"],
        ..read("CITATION.cff", CFF)
    },
    Format {
        aliases: &["dataset.codemeta.json"],
        ..read("codemeta.json", "codemeta")
    },
    read(".zenodo.json", "zenodo"),
    manifest("Cargo.toml", "cargo"),
    manifest("pyproject.toml", "pep621"),
    manifest("package.json", "npm"),
    manifest("PKG-INFO", "pkg-info"),
    manifest("METADATA", "pkg-info"),
    Format {
        public: false,
        ..read("arxiv.json", "arxiv")
    },
    known("typst.toml"),
    manifest("_extension.yml", "quarto"),
    manifest("_extension.yaml", "quarto"),
    manifest("DESCRIPTION", "r-description"),
    manifest("Project.toml", "julia"),
    manifest("JuliaProject.toml", "julia"),
    manifest("composer.json", "composer"),
    manifest("pom.xml", "maven"),
    known("ro-crate-metadata.json"),
    known("croissant.json"),
];

impl Format {
    fn names(&self) -> impl Iterator<Item = &'static str> {
        std::iter::once(self.name).chain(self.aliases.iter().copied())
    }
}

/// Native CLI paths reach here unchanged, so a Windows path names its file after a backslash.
pub fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The mapping format id of a readable file, by its exact filename.
pub fn id(path: &str) -> Option<&'static str> {
    let name = basename(path);
    FORMATS
        .iter()
        .find(|format| format.names().any(|known| known == name))
        .and_then(|format| format.id)
}

/// A manifest or known-only file in any case: citesync never writes one, and lint reports it as
/// unsupported unless its exact filename is readable.
pub fn read_only(path: &str) -> bool {
    let name = basename(path);
    FORMATS
        .iter()
        .filter(|format| format.manifest || format.id.is_none())
        .any(|format| format.names().any(|known| known.eq_ignore_ascii_case(name)))
}

pub fn is_manifest(id: &str) -> bool {
    FORMATS
        .iter()
        .any(|format| format.manifest && format.id == Some(id))
}

/// The readable filenames users give: the lint filename hints and the files a project scans.
pub fn readable() -> impl Iterator<Item = &'static str> {
    FORMATS
        .iter()
        .filter(|format| format.public && format.id.is_some())
        .map(|format| format.name)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The double-quoted strings in `text` between `start` and the next `end`.
    fn quoted<'a>(text: &'a str, start: &str, end: &str) -> BTreeSet<&'a str> {
        let (_, rest) = text.split_once(start).unwrap_or_default();
        let block = rest.split_once(end).map_or(rest, |(block, _)| block);
        block.split('"').skip(1).step_by(2).collect()
    }

    fn public() -> BTreeSet<&'static str> {
        FORMATS
            .iter()
            .filter(|f| f.public)
            .map(|f| f.name)
            .collect()
    }

    #[test]
    fn worker_and_openapi_lists_match_the_table() {
        let transport = include_str!("../../../api/rust/transport.ts");
        assert_eq!(quoted(transport, "SOURCE_NAMES = new Set([", "]"), public());
        let openapi = include_str!("../../../api/rust/openapi-v1.json");
        let lint = quoted(openapi, "\"LintFilename\": {", "]");
        assert_eq!(
            lint.into_iter()
                .filter(|s| !matches!(*s, "type" | "string" | "enum"))
                .collect::<BTreeSet<_>>(),
            readable().collect()
        );
        let (_, source) = openapi.split_once("\"Source\": {").unwrap_or_default();
        assert_eq!(quoted(source, "\"enum\": [", "]"), public());
    }

    #[test]
    fn playground_lists_match_the_table() {
        let lookup = include_str!("../../../playground/lookup.mjs");
        let (_, rest) = lookup.split_once("const formats = [").unwrap_or_default();
        let block = rest.split_once("];").map_or(rest, |(block, _)| block);
        let rows: Vec<Vec<&str>> = block
            .lines()
            .filter(|line| line.contains('"'))
            .map(|line| line.split('"').skip(1).step_by(2).collect())
            .collect();
        assert!(!rows.is_empty());
        for row in rows {
            let [id, name] = row[..] else {
                panic!("{row:?}")
            };
            assert!(
                FORMATS
                    .iter()
                    .any(|f| f.public && f.name == name && f.id == Some(id)),
                "lookup.mjs pairs {id} with {name}"
            );
        }
        let detect = include_str!("../../../playground/detect.mjs");
        let detected: BTreeSet<_> = detect
            .split("push(\"")
            .skip(1)
            .chain(detect.split("return [\"").skip(1))
            .filter_map(|rest| rest.split_once('"').map(|(name, _)| name))
            .collect();
        assert!(detected.len() > 5, "{detected:?}");
        assert!(detected.is_subset(&public()), "{detected:?}");
    }

    #[test]
    fn lookups_use_the_table() {
        assert_eq!(id("dir/citation.cff"), Some(CFF));
        assert_eq!(id("a\\METADATA"), Some("pkg-info"));
        assert_eq!(id("typst.toml"), None);
        assert!(
            read_only("x/CARGO.TOML") && read_only("typst.toml") && !read_only("codemeta.json")
        );
        assert!(is_manifest("npm") && !is_manifest("zenodo"));
    }
}
