//! Bounded edits of CFF author sequences.

use std::ops::Range;
use yaml_edit::{AsYaml, SyntaxKind, YamlNode, yaml_eq};

use super::parse_document;

/// Arrange a CFF document's authors as in the caller's ordered YAML author list.
///
/// Keep every existing mapping, match it by parsed value and copy its original
/// bytes. A new mapping uses the caller's bytes. This does not plan metadata
/// edits or match author identities.
///
/// Accept nonempty indented block sequences of mappings. A contiguous comment
/// immediately before an item at the same indentation belongs to that item.
/// Documents with anchors or aliases are out of scope.
pub fn arrange_authors(source: &str, ordered: &str) -> Result<String, String> {
    let Authors {
        range,
        indent,
        mut items,
    } = author_blocks(source)?;
    let wanted = author_blocks(ordered)?;
    if indent != wanted.indent {
        return Err("author lists must use the same indentation".to_owned());
    }

    let mut result = source[..range.start].to_owned();
    for (record, proposed) in &wanted.items {
        let found = items
            .iter()
            .position(|(existing, _)| yaml_eq(existing, record));
        let text = found.map_or(*proposed, |index| items.remove(index).1);
        result.push_str(text);
    }
    if !items.is_empty() {
        return Err("the experiment cannot remove or replace an author".to_owned());
    }
    result.push_str(&source[range.end..]);
    Ok(result)
}

struct Authors<'a> {
    range: Range<usize>,
    indent: &'a str,
    items: Vec<(YamlNode, &'a str)>,
}

fn author_blocks(source: &str) -> Result<Authors<'_>, String> {
    let (_, document) = parse_document(source)?;
    let authors = document
        .as_mapping()
        .and_then(|root| root.get_sequence("authors"))
        .filter(|authors| !authors.is_flow_style())
        .ok_or("expected an indented block author list")?;
    let tree = authors.as_node().ok_or("expected an author syntax tree")?;

    // An anchor may wrap the list itself while its alias sits outside it.
    if document
        .as_node()
        .ok_or("expected a document syntax tree")?
        .descendants_with_tokens()
        .any(|element| matches!(element.kind(), SyntaxKind::ANCHOR | SyntaxKind::ALIAS))
    {
        return Err(
            "the experiment does not move authors in documents with anchors or aliases".to_owned(),
        );
    }
    let mut entries = tree
        .children()
        .filter(|node| node.kind() == SyntaxKind::SEQUENCE_ENTRY);
    let mut items = Vec::new();
    let mut range = 0..0;
    let mut common_indent = None;
    for record in authors.values() {
        let entry = entries
            .next()
            .ok_or("could not locate every author in the source")?;
        let offsets = entry.text_range();
        let start = usize::from(offsets.start());
        let end = usize::from(offsets.end());
        let before_dash = &source[..start];
        let indent = before_dash.rsplit('\n').next().unwrap_or_default();
        if record.as_mapping().is_none()
            || indent.is_empty()
            || !indent.bytes().all(|byte| byte == b' ')
            || common_indent
                .replace(indent)
                .is_some_and(|last| last != indent)
            || !source[start..end].ends_with('\n')
        {
            return Err(
                "expected consistently indented author mappings ending in a newline".to_owned(),
            );
        }

        let start = leading_comment_start(source, start - indent.len(), indent);
        if items.is_empty() {
            range.start = start;
        } else if range.end != start {
            return Err("ambiguous whitespace or comments between authors".to_owned());
        }
        range.end = end;
        items.push((record, &source[start..end]));
    }

    if entries.next().is_some() {
        return Err("could not match every author to its source".to_owned());
    }

    Ok(Authors {
        range,
        indent: common_indent.ok_or("expected at least one author")?,
        items,
    })
}

fn leading_comment_start(source: &str, mut start: usize, indent: &str) -> usize {
    while let Some(previous_lines) = source[..start].strip_suffix('\n') {
        let line = previous_lines.rsplit('\n').next().unwrap_or_default();
        if !line
            .strip_prefix(indent)
            .is_some_and(|text| text.starts_with('#'))
        {
            break;
        }
        start = previous_lines.len() - line.len();
    }
    start
}

#[cfg(test)]
#[path = "../tests/support/author_order.rs"]
mod author_order;

#[cfg(test)]
mod tests {
    use super::arrange_authors;
    use super::author_order::{ADA, ALAN, GRACE, PLANTED, check_author_order};

    #[test]
    fn matches_python_author_order_without_moving_comments_to_other_authors() -> Result<(), String>
    {
        check_author_order(arrange_authors)
    }

    #[test]
    fn refuses_ambiguous_inter_item_trivia() {
        let source = format!("authors:\n{ADA}\n  # note before Alan\n{ALAN}");
        let order = format!("authors:\n{ALAN}{ADA}");
        assert!(
            arrange_authors(&source, &order)
                .is_err_and(|error| error == "ambiguous whitespace or comments between authors")
        );
    }

    #[test]
    fn refuses_author_lists_outside_the_experiment() {
        let wanted = format!("authors:\n{ADA}{ALAN}");
        for source in [
            "authors: [{name: Ada}, {name: Alan}]\n",
            "authors:\n- name: Ada\n",
            "authors:\n  - Ada\n",
            "authors:\n  - name: Ada",
            "authors:\n  - name: Ada\n   - name: Alan\n",
        ] {
            assert!(arrange_authors(source, source).is_err(), "{source:?}");
        }
        let shifted = wanted
            .lines()
            .map(|line| {
                if line.starts_with(' ') {
                    format!("  {line}\n")
                } else {
                    format!("{line}\n")
                }
            })
            .collect::<String>();
        assert!(
            arrange_authors(&wanted, &shifted)
                .is_err_and(|error| error == "author lists must use the same indentation")
        );
    }

    #[test]
    fn refuses_moves_with_anchors_or_aliases() {
        let anchored = format!("authors:\n  - &a\n    given-names: Ada\n{ALAN}");
        let mut aliased = format!("contact: &c Lab\nauthors:\n{ADA}{ALAN}");
        aliased.push_str("    affiliation: *c\n");
        let order = format!("authors:\n{ALAN}{ADA}");
        let wrapped = format!("authors: &people\n{ADA}{ALAN}mirror: *people\n");
        for source in [anchored, aliased, wrapped] {
            assert!(
                arrange_authors(&source, &order)
                    .is_err_and(|error| error.contains("documents with anchors or aliases"))
            );
        }
    }

    #[test]
    fn refuses_to_remove_or_replace_an_existing_author() {
        assert!(arrange_authors(PLANTED, &format!("authors:\n{ADA}{GRACE}")).is_err());
    }
}
