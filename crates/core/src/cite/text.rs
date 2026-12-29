//! Read a provider's title or abstract, which can carry HTML, JATS or MathML, as plain text.

use super::clean;
use unicode_normalization::UnicodeNormalization;

/// `text` without its known tags and with its entities decoded.
///
/// Providers also send markup escaped once or twice (`&amp;lt;i&amp;gt;`), and three passes read
/// both. The fixed count keeps a long `&amp;amp;amp;…` linear.
pub(super) fn plain_text(text: &str) -> String {
    let mut text = text.to_owned();
    for _ in 0..3 {
        text = decode_entities(&strip_tags(&text));
    }
    clean(&text)
}

fn strip_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('<') {
        out.push_str(before);
        let (replacement, tail) = tag(after).unwrap_or(("<", after));
        out.push_str(replacement);
        rest = tail;
    }
    out + rest
}

/// What replaces the known tag that `after` (the text past a `<`) starts with, and the text past
/// it. A block tag separates words; an inline one does not. Any other `<` is text, as in `a < b`.
fn tag(after: &str) -> Option<(&'static str, &str)> {
    // Stopping at the next `<` keeps a run of unclosed tags linear.
    let (inner, tail) = after.split_at(after.find(['<', '>'])?);
    let tail = tail.strip_prefix('>')?;
    let (closing, inner) = inner
        .strip_prefix('/')
        .map_or((false, inner), |inner| (true, inner));
    let inner = inner.strip_suffix('/').unwrap_or(inner);
    let (name, attributes) = inner.split_at(inner.find(char::is_whitespace).unwrap_or(inner.len()));
    // `x <b and c> y` is a comparison: an attribute is one word before `=`.
    let is_tag = attributes.trim().is_empty()
        || (!closing
            && attributes
                .split_once('=')
                .is_some_and(|(key, _)| key.split_whitespace().count() == 1));
    if !is_tag {
        return None;
    }
    let name = name.to_ascii_lowercase();
    let replacement = match name.split_once(':').unwrap_or(("", &name)) {
        (
            "" | "jats",
            "p" | "br" | "div" | "ul" | "ol" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            | "blockquote" | "pre" | "table" | "tr" | "td" | "th",
        )
        | ("jats", "title" | "sec" | "list" | "list-item" | "label" | "disp-formula") => " ",
        ("jats" | "mml", _)
        | (
            "",
            "a" | "b" | "i" | "u" | "s" | "em" | "strong" | "sub" | "sup" | "span" | "small"
            | "big" | "font" | "tt" | "code" | "strike" | "del" | "ins" | "mark" | "cite" | "q"
            | "bold" | "italic" | "underline" | "monospace" | "sc" | "scp" | "inline-formula"
            | "tex-math" | "math" | "semantics" | "annotation" | "mrow" | "mi" | "mn" | "mo" | "ms"
            | "mtext" | "mspace" | "mstyle" | "msub" | "msup" | "msubsup" | "mover" | "munder"
            | "munderover" | "mfrac" | "msqrt" | "mroot" | "mfenced" | "mpadded" | "mphantom"
            | "mmultiscripts" | "mprescripts" | "mtable" | "mtr" | "mtd",
        ) => "",
        _ => return None,
    };
    Some((replacement, tail))
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        let end = after
            .find(|ch: char| ch != '#' && !ch.is_ascii_alphanumeric())
            .unwrap_or(after.len());
        let (name, tail) = after.split_at(end);
        if let Some((decoded, tail)) = entity(name).zip(tail.strip_prefix(';')) {
            out.push_str(&decoded);
            rest = tail;
        } else {
            out.push('&');
            rest = after;
        }
    }
    out + rest
}

/// The text of a numeric entity, or of a named one that titles and abstracts use.
fn entity(name: &str) -> Option<String> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => number.parse(),
        };
        return char::from_u32(code.ok()?)
            .filter(|ch| !ch.is_control() || ch.is_whitespace())
            .map(String::from);
    }
    let text = match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "ndash" => "–",
        "mdash" => "—",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "hellip" => "…",
        "deg" => "°",
        "micro" => "µ",
        "times" => "×",
        "plusmn" => "±",
        "szlig" => "ß",
        "oslash" => "ø",
        "Oslash" => "Ø",
        "aelig" => "æ",
        "AElig" => "Æ",
        "aring" => "å",
        "Aring" => "Å",
        _ => return accented(name),
    };
    Some(text.into())
}

/// The accented letter of a Latin-1 entity: `eacute` is `e` with an acute accent.
fn accented(name: &str) -> Option<String> {
    let mut rest = name.chars();
    let letter = rest.next()?;
    let (letters, mark) = match rest.as_str() {
        "grave" => ("aeiou", '\u{300}'),
        "acute" => ("aeiouy", '\u{301}'),
        "circ" => ("aeiou", '\u{302}'),
        "tilde" => ("ano", '\u{303}'),
        "uml" => ("aeiouy", '\u{308}'),
        "cedil" => ("c", '\u{327}'),
        _ => return None,
    };
    letters
        .contains(letter.to_ascii_lowercase())
        .then(|| [letter, mark].into_iter().nfc().collect())
}

#[cfg(test)]
mod tests {
    use super::plain_text;

    #[test]
    fn reads_markup_as_text_and_keeps_a_literal_angle_bracket() {
        for (raw, expected) in [
            ("A <i>Homo</i> &amp; B", "A Homo & B"),
            ("H<sub>2</sub>O and <B>bold</B>", "H2O and bold"),
            ("<i>a <b>nested</b></i> tag", "a nested tag"),
            ("<i>unclosed", "unclosed"),
            ("closed</i> only", "closed only"),
            ("cut off <i", "cut off <i"),
            ("One<br/>two<br />three", "One two three"),
            ("<p class=\"x\">One</p><p>Two</p>", "One Two"),
            (
                "<jats:title>Abstract</jats:title><jats:p>Some <jats:italic>text</jats:italic></jats:p>",
                "Abstract Some text",
            ),
            (
                "<mml:math xmlns:mml=\"http://www.w3.org/1998/Math/MathML\" display=\"inline\"><mml:msub><mml:mi>CO</mml:mi><mml:mn>2</mml:mn></mml:msub></mml:math> uptake",
                "CO2 uptake",
            ),
            ("<math><mi>x</mi><mo>&lt;</mo><mi>y</mi></math>", "x<y"),
            ("a < b", "a < b"),
            ("a &lt; b &gt; c", "a < b > c"),
            ("p<0.05 and q>1", "p<0.05 and q>1"),
            ("p <p=0.05>", "p <p=0.05>"),
            ("a <b and c> d", "a <b and c> d"),
            ("a <b and c=d> e", "a <b and c=d> e"),
            ("a <<i>b</i>", "a <b"),
            ("a <> b </> c < > d", "a <> b </> c < > d"),
            ("Vec<T> in <lens>", "Vec<T> in <lens>"),
            ("see <https://example.org/>", "see <https://example.org/>"),
            ("&lt;i&gt;Homo&lt;/i&gt;", "Homo"),
            (
                "&amp;lt;i&amp;gt;Homo&amp;lt;/i&amp;gt; &amp;amp; B",
                "Homo & B",
            ),
            ("&#233; &#xE9; &#Xe9; &eacute;", "é é é é"),
            ("&Uuml;ber &ccedil;a &Oslash;", "Über ça Ø"),
            (
                "&#0; &#146; &#xD800; &#x110000; &#99999999999; &#; &#x;",
                "&#0; &#146; &#xD800; &#x110000; &#99999999999; &#; &#x;",
            ),
            ("a&#8238;b&#10;c&nbsp;d", "a b c d"),
            ("AT&T; R&D &unknown; &amp", "AT&T; R&D &unknown; &amp"),
            ("&", "&"),
            ("é<é>&é;", "é<é>&é;"),
            ("<i></i>", ""),
        ] {
            assert_eq!(plain_text(raw), expected, "{raw}");
        }
    }

    #[test]
    fn reads_long_hostile_text_in_linear_time() {
        let count = 100_000;
        for part in ["<i a=", "<", "&", "&#", "amp;", "&lt;", "<p>"] {
            assert!(plain_text(&part.repeat(count)).len() <= part.len() * count);
        }
        assert!(plain_text(&format!("&{}", "amp;".repeat(count))).starts_with("&amp;"));
    }
}
