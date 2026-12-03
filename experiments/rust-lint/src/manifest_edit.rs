//! Native source-span editing for PEP 621, Cargo and Typst manifests.

use crate::crosswalk;
use std::ops::Range;
use toml_edit::{Document, Item, TableLike, Value};

const TERMS: [&str; 3] = ["version", "license", "codeRepository"];

pub(super) struct Manifest {
    document: Document<String>,
    format: &'static str,
    edits: Vec<(Range<usize>, String)>,
}

impl Manifest {
    pub(super) fn parse(format: &str, text: &str) -> Result<Self, String> {
        let format = match format {
            "pep621" => "pep621",
            "cargo" => "cargo",
            "typst" => "typst",
            _ => return Err(format!("{format}: unsupported TOML manifest format")),
        };
        if text.len() > crate::MAX_BYTES {
            return Err("use a metadata file smaller than 1 MB".into());
        }
        let document = Document::parse(text.to_owned()).map_err(|error| error.to_string())?;
        Ok(Self {
            document,
            format,
            edits: Vec::new(),
        })
    }

    fn field_item(&self, path: &str, read: bool) -> Result<Option<&Item>, String> {
        let (parent, key) = path
            .rsplit_once('.')
            .ok_or_else(|| format!("{path:?}: expected a nested manifest scalar"))?;
        if parent.split('.').chain([key]).any(|part| {
            part.is_empty()
                || !part
                    .bytes()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'-'))
        }) {
            return Err(format!("{path:?}: expected a simple mapped manifest path"));
        }
        let root = self.document.as_table();
        let virtual_workspace = self.format == "cargo"
            && parent.split('.').next() == Some("package")
            && !root.contains_key("package")
            && root.contains_key("workspace");
        let start = if virtual_workspace {
            if !read {
                return Err(
                    "Cargo virtual workspace fields are not editable package values".into(),
                );
            }
            root.get("workspace").and_then(Item::as_table_like)
        } else {
            Some(root as &dyn TableLike)
        };
        let Some(start) = start else { return Ok(None) };
        let table = parent
            .split('.')
            .try_fold(start, |table, name| table.get(name)?.as_table_like());
        let Some(table) = table else { return Ok(None) };

        if self.format == "pep621"
            && let Some(dynamic) = table.get("dynamic")
        {
            let fields = dynamic
                .as_array()
                .ok_or("PEP 621 dynamic must be a list of field names")?;
            for field in fields {
                let field = field
                    .as_str()
                    .ok_or("PEP 621 dynamic must contain only field names")?;
                if field == key {
                    return if read {
                        Ok(None)
                    } else {
                        Err(format!("PEP 621 field {key:?} is dynamic"))
                    };
                }
            }
        }

        let item = table.get(key).or_else(|| {
            if self.format != "pep621" || parent != "project.urls" {
                return None;
            }
            table
                .iter()
                .find_map(|(label, item)| (pep621_label(label) == Some(key)).then_some(item))
        });
        let Some(item) = item else { return Ok(None) };
        if self.format == "cargo"
            && item
                .as_table_like()
                .and_then(|table| table.get("workspace"))
                .and_then(Item::as_bool)
                == Some(true)
        {
            if read
                && let Some(inherited) = root
                    .get("workspace")
                    .and_then(|workspace| workspace.get(parent))
                    .and_then(|package| package.get(key))
            {
                return Ok(Some(inherited));
            }
            return Err(format!(
                "Cargo field {key:?} is inherited from [workspace.package]"
            ));
        }
        Ok(Some(item))
    }

    fn scalar_item(&self, path: &str, read: bool) -> Result<Option<&Value>, String> {
        let Some(item) = self.field_item(path, read)? else {
            return Ok(None);
        };
        if self.format == "pep621"
            && crosswalk::path(self.format, "license") == Ok(path)
            && let Some(table) = item.as_table_like()
        {
            return Ok(table
                .get("text")
                .and_then(Item::as_value)
                .filter(|value| value.is_str()));
        }
        if !item.is_str() {
            return Err(format!("manifest field {path:?} must be a string"));
        }
        Ok(item.as_value())
    }

    pub(super) fn keywords(&self, path: &str) -> Result<Option<Vec<String>>, String> {
        let Some(item) = self.field_item(path, true)? else {
            return Ok(None);
        };
        let array = item
            .as_array()
            .ok_or("manifest keywords must be an array")?;
        let words = array
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or("manifest keywords must contain only strings")
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok((!words.is_empty()).then_some(words))
    }

    pub(super) fn author_names(&self, path: &str, leaf: Option<&str>) -> Result<Vec<&str>, String> {
        let (parent, key) = path
            .rsplit_once('.')
            .ok_or("expected a nested manifest author path")?;
        let root = self.document.as_table();
        let table = parent
            .split('.')
            .try_fold(root as &dyn TableLike, |table, name| {
                table.get(name)?.as_table_like()
            });
        let inherited = || root.get("workspace")?.get(parent)?.get(key);
        let item = match table.and_then(|table| table.get(key)) {
            Some(item)
                if self.format == "cargo"
                    && item.get("workspace").and_then(Item::as_bool) == Some(true) =>
            {
                Some(
                    inherited()
                        .ok_or("Cargo author list may be inherited from a parent workspace")?,
                )
            }
            None if self.format == "cargo" && table.is_none() => inherited(),
            item => item,
        };
        let names = match item {
            Some(item) if let Some(items) = item.as_array() => items
                .iter()
                .filter_map(|value| {
                    if let Some(leaf) = leaf {
                        value.as_inline_table()?.get(leaf)?.as_str()
                    } else {
                        value.as_str()
                    }
                })
                .collect(),
            Some(item) if let (Some(items), Some(leaf)) = (item.as_array_of_tables(), leaf) => {
                items
                    .iter()
                    .filter_map(|table| table.get(leaf)?.as_str())
                    .collect()
            }
            _ => Vec::new(),
        };
        Ok(names)
    }

    pub(super) fn scalar(
        &self,
        path: &'static str,
    ) -> Result<Option<(&'static str, String)>, String> {
        let mapped = TERMS
            .into_iter()
            .any(|term| crosswalk::path(self.format, term) == Ok(path));
        if !mapped {
            return Err(
                "native TOML manifest sync handles only mapped version, licence and repository fields".into(),
            );
        }
        for slot in path.split(" | ") {
            if let Some(value) = self.scalar_item(slot, true)?
                && let Some(text) = value.as_str()
                && (crosswalk::path(self.format, "codeRepository") != Ok(path)
                    || crate::sync::is_repository(text))
            {
                return Ok(Some((slot, text.to_owned())));
            }
        }
        Ok(None)
    }

    pub(super) fn scalar_editable(&self, slot: &str) -> bool {
        matches!(self.scalar_item(slot, false), Ok(Some(_)))
    }

    pub(super) fn replace(&mut self, slot: &str, value: &str) -> Result<(), String> {
        let term = TERMS
            .into_iter()
            .find(|term| {
                crosswalk::path(self.format, term)
                    .is_ok_and(|path| path.split(" | ").any(|part| part == slot))
            })
            .ok_or("native TOML manifest sync handles only mapped version, licence and repository fields")?;
        if value.is_empty() || value.chars().any(char::is_control) {
            return Err("manifest scalar replacement must be non-empty printable text".into());
        }
        if term == "license"
            && !value
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'.' | b'+'))
        {
            return Err("native TOML manifest sync needs a single SPDX licence identifier".into());
        }
        let item = self
            .scalar_item(slot, false)?
            .ok_or("no existing manifest scalar to replace")?;
        if item.as_str() == Some(value) {
            return Ok(());
        }
        let edit = self.string_edit(item, value)?;
        self.edits.push(edit);
        Ok(())
    }

    pub(super) fn replace_author(
        &mut self,
        path: &str,
        leaf: Option<&str>,
        length: usize,
        index: usize,
        name: &str,
    ) -> bool {
        fn entry<'a>(
            item: &'a Item,
            leaf: Option<&str>,
            length: usize,
            index: usize,
        ) -> Option<&'a Value> {
            if let Some(array) = item.as_array().filter(|array| array.len() == length) {
                let value = array.get(index)?;
                return if let Some(key) = leaf {
                    let person = value.as_inline_table().filter(|person| person.len() == 1)?;
                    person.get(key)
                } else {
                    Some(value)
                };
            }
            let key = leaf?;
            let tables = item
                .as_array_of_tables()
                .filter(|tables| tables.len() == length)?;
            let person = tables.get(index).filter(|table| table.len() == 1)?;
            person.get(key)?.as_value()
        }

        let delimiters = ['<', '>', '(', ')'];
        if name.contains(delimiters) || name.chars().any(char::is_control) {
            return false;
        }
        let edit = self
            .field_item(path, false)
            .ok()
            .flatten()
            .and_then(|item| entry(item, leaf, length, index))
            .filter(|value| {
                value
                    .as_str()
                    .is_some_and(|name| !name.contains(delimiters))
            })
            .and_then(|value| self.string_edit(value, name).ok());
        if let Some(edit) = edit {
            self.edits.push(edit);
            true
        } else {
            false
        }
    }

    fn string_edit(&self, item: &Value, value: &str) -> Result<(Range<usize>, String), String> {
        let span = item
            .span()
            .ok_or("missing source span for manifest scalar")?;
        let original = self
            .document
            .raw()
            .get(span.clone())
            .ok_or("invalid manifest scalar span")?;
        let replacement = if original.starts_with("\"\"\"") || original.starts_with("'''") {
            return Err("native TOML manifest sync does not rewrite multiline strings".into());
        } else if original.starts_with('"') {
            serde_json::to_string(value).map_err(|error| error.to_string())?
        } else if original.starts_with('\'') && !value.contains('\'') {
            format!("'{value}'")
        } else {
            return Err("replacement cannot retain the manifest string's quoting".into());
        };
        Ok((span, replacement))
    }

    pub(super) fn render(mut self) -> Result<String, String> {
        self.edits.sort_unstable_by_key(|(span, _)| span.start);
        let text = self.document.raw();
        let mut output = String::with_capacity(text.len());
        let mut previous = 0;
        for (span, value) in self.edits {
            let before = text
                .get(previous..span.start)
                .ok_or("overlapping or invalid manifest edits")?;
            output.push_str(before);
            output.push_str(&value);
            previous = span.end;
        }
        output.push_str(text.get(previous..).ok_or("invalid final manifest edit")?);
        Ok(output)
    }
}

pub(super) fn pep621_label(label: &str) -> Option<&'static str> {
    let key: String = label
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    match key.as_str() {
        "source" | "sourcecode" => Some("Source"),
        "repository" => Some("Repository"),
        "homepage" => Some("Homepage"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_compares_and_writes_the_existing_manifest_slots() -> Result<(), String> {
        let source = r#"{"@context":"https://w3id.org/codemeta/3.0","version":"2.0","license":"https://spdx.org/licenses/Apache-2.0"}"#;
        for (name, table) in [("pyproject.toml", "project"), ("Cargo.toml", "package")] {
            let target = format!("[{table}]\r\nversion = '1.0' # pin\r\nlicense = \"MIT\"\r\n");
            let run = |held, write| {
                crate::sync::plan_sync(
                    "codemeta.json",
                    source,
                    name,
                    held,
                    &["version", "license"],
                    write,
                )
            };
            let check = run(&target, false)?;
            assert_eq!(check.report.exit_code(), 1);
            assert_eq!(check.report.findings.len(), 2);
            assert!(check.replacement.is_none());
            let version = if name == "Cargo.toml" { "2.0.0" } else { "2.0" };
            let write = run(&target, true)?
                .replacement
                .ok_or("missing manifest replacement")?;
            assert_eq!(
                write,
                format!("[{table}]\r\nversion = '{version}' # pin\r\nlicense = \"Apache-2.0\"\r\n")
            );
            let repeat = run(&write, true)?;
            assert_eq!(repeat.report.exit_code(), 0);
            assert!(repeat.replacement.is_none());
        }
        Ok(())
    }

    #[test]
    fn splices_only_the_mapped_strings() -> Result<(), String> {
        for (format, table) in [("pep621", "project"), ("cargo", "package")] {
            let input = format!(
                "# keep this header\r\n[{table}]\r\nname = \"example\"\r\n\"version\"  = '1.0' # pin\r\nlicense = \"MIT\" # metadata\r\n\r\n[other]\r\nversion = \"1.0\"\r\n"
            );
            let mut manifest = Manifest::parse(format, &input)?;
            for (term, expected, updated) in
                [("version", "1.0", "2.0"), ("license", "MIT", "Apache-2.0")]
            {
                let (slot, current) = manifest
                    .scalar(crosswalk::path(format, term)?)?
                    .ok_or("missing scalar")?;
                assert_eq!(current, expected);
                manifest.replace(slot, updated)?;
            }
            let output = manifest.render()?;
            assert_eq!(
                output,
                input
                    .replace("'1.0' # pin", "'2.0' # pin")
                    .replace("\"MIT\" # metadata", "\"Apache-2.0\" # metadata")
            );
            let mut parsed = Manifest::parse(format, &output)?;
            parsed.replace(crosswalk::path(format, "version")?, "2.0")?;
            assert_eq!(parsed.render()?, output);
        }
        Ok(())
    }

    #[test]
    fn refuses_dynamic_or_inherited_selected_fields() -> Result<(), String> {
        for (format, text, reason) in [
            (
                "pep621",
                "[project]\ndynamic = ['version']\nversion = '1.0'\n",
                "dynamic",
            ),
            ("pep621", "[project]\ndynamic = ['version']\n", "dynamic"),
            (
                "cargo",
                "[package]\nversion.workspace = true\n",
                "inherited",
            ),
            (
                "cargo",
                "[package]\nversion = { workspace = true }\n",
                "inherited",
            ),
        ] {
            let mut manifest = Manifest::parse(format, text)?;
            let slot = crosswalk::path(format, "version")?;
            if format == "pep621" {
                assert_eq!(manifest.scalar(slot)?, None);
            } else {
                assert!(matches!(manifest.scalar(slot), Err(error) if error.contains(reason)));
            }
            assert!(
                matches!(manifest.replace(slot, "2.0"), Err(error) if error.contains(reason)),
                "{text}"
            );
            assert_eq!(manifest.render()?, text);
        }
        Ok(())
    }

    #[test]
    fn reads_virtual_workspace_fields_without_allowing_edits() -> Result<(), String> {
        let original = "[workspace.package]\nversion = '1.0'\n";
        let mut manifest = Manifest::parse("cargo", original)?;
        let path = crosswalk::path("cargo", "version")?;
        assert_eq!(manifest.scalar(path)?, Some((path, "1.0".into())));
        assert!(manifest.replace(path, "2.0").is_err());
        assert_eq!(manifest.render()?, original);
        Ok(())
    }

    #[test]
    fn refuses_missing_multiline_or_non_single_licence_replacements() -> Result<(), String> {
        let input = "[project]\nlicense = \"MIT\"\nversion = '''1.0'''\n";
        let mut manifest = Manifest::parse("pep621", input)?;
        assert!(
            manifest
                .replace(crosswalk::path("pep621", "name")?, "other")
                .is_err()
        );
        assert!(
            manifest
                .replace(crosswalk::path("pep621", "version")?, "2.0")
                .is_err()
        );
        assert!(
            manifest
                .replace(crosswalk::path("pep621", "license")?, "MIT OR Apache-2.0")
                .is_err()
        );
        assert_eq!(manifest.render()?, input);
        Ok(())
    }
}
