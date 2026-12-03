//! Experiment in source-preserving CFF edits.
mod sequence;
pub use sequence::arrange_authors;

use yaml_edit::validator::{Severity, Validator};
use yaml_edit::{Document, ScalarStyle, ScalarValue, YamlFile};

/// Replace an existing plain or quoted scalar in one CFF author.
///
/// A caller supplies the field and value. This does not read a metadata mapping
/// or decide which author or field a write should change.
pub fn replace_author_scalar(
    source: &str,
    index: usize,
    key: &str,
    replacement: &str,
) -> Result<String, String> {
    let (file, document) = parse_document(source)?;
    let author = document
        .as_mapping()
        .and_then(|root| root.get_sequence("authors"))
        .and_then(|authors| authors.get(index))
        .and_then(|author| author.as_mapping().cloned())
        .ok_or("expected an author mapping at the requested index")?;
    let field = author
        .get(key)
        .and_then(|node| node.as_scalar().map(ScalarValue::from_scalar))
        .ok_or("expected an existing author scalar")?;
    if field.value() == replacement {
        return Ok(source.to_owned());
    }

    let value = match field.style() {
        ScalarStyle::Plain => ScalarValue::string(replacement),
        style @ (ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted) => {
            ScalarValue::with_style(replacement, style)
        }
        _ => return Err("the experiment does not replace block scalars".to_owned()),
    };
    author.set(key, value);
    Ok(file.to_string())
}

fn parse_document(source: &str) -> Result<(YamlFile, Document), String> {
    let file: YamlFile = source
        .parse()
        .map_err(|error: yaml_edit::YamlError| error.to_string())?;
    let mut documents = file.documents();
    let document = documents.next().ok_or("expected one YAML document")?;
    if documents.next().is_some() {
        return Err("expected one YAML document".to_owned());
    }
    if let Some(first) = Validator::new()
        .validate(&document)
        .into_iter()
        .find(|violation| violation.severity == Severity::Error)
    {
        return Err(first.to_string());
    }

    drop(documents);
    Ok((file, document))
}

#[cfg(test)]
mod tests {
    use super::replace_author_scalar;

    const PLANTED: &str = include_str!("../../../tests/write/planted/CITATION.cff");
    const PYTHON_WRITE: &str = include_str!("../../../tests/write/expected/CITATION.cff");
    const FIELD: &str = "given-names";

    #[test]
    fn corrects_the_same_author_scalar_as_python() -> Result<(), String> {
        let written = replace_author_scalar(PLANTED, 1, FIELD, "Alan")?;
        let expected = PLANTED.replacen(r#"given-names: "Alan M.""#, r#"given-names: "Alan""#, 1);

        assert!(PYTHON_WRITE.contains(r#"given-names: "Alan""#));
        assert_eq!(written, expected);
        assert_eq!(replace_author_scalar(&written, 1, FIELD, "Alan")?, written);
        Ok(())
    }

    #[test]
    fn keeps_an_unchanged_document_byte_for_byte() {
        assert_eq!(
            replace_author_scalar(PLANTED, 1, FIELD, "Alan M.").as_deref(),
            Ok(PLANTED)
        );
    }

    #[test]
    fn quotes_new_values_and_keeps_the_inline_comment() -> Result<(), String> {
        for (old, value, rendered) in [
            ("'Ada'", "D'Angelo", "'D''Angelo'"),
            (r#""Ada""#, r#"Ada "A.""#, r#""Ada \"A.\"""#),
            ("Ada", "null", "'null'"),
        ] {
            let input = format!("authors:\n  - {FIELD}: {old}  # evidence\n");
            let output = replace_author_scalar(&input, 0, FIELD, value)?;
            assert_eq!(
                output,
                format!("authors:\n  - {FIELD}: {rendered}  # evidence\n")
            );
            let parsed: yaml_edit::YamlFile = output
                .parse()
                .map_err(|error: yaml_edit::YamlError| error.to_string())?;
            let actual = parsed
                .document()
                .and_then(|document| document.as_mapping())
                .and_then(|root| root.get_sequence("authors"))
                .and_then(|authors| authors.get(0))
                .and_then(|author| author.get(FIELD))
                .and_then(|field| field.as_scalar().map(yaml_edit::Scalar::as_string));
            assert_eq!(actual.as_deref(), Some(value));
        }
        Ok(())
    }

    #[test]
    fn refuses_an_invalid_document_with_a_location() {
        assert!(
            replace_author_scalar("authors: [\n", 0, FIELD, "Alan")
                .is_err_and(|message| message.starts_with("Parse error at line "))
        );
        assert!(
            replace_author_scalar(
                "authors:\n  - given-names: Ada\n    given-names: Grace\n",
                0,
                FIELD,
                "Alan"
            )
            .is_err_and(|message| message.contains("3:5") && message.contains("Duplicate"))
        );
    }
}
