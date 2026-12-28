//! A deterministic writer for the subset of YAML a proxy configuration uses.
//!
//! The crate takes no YAML dependency: the reference dumped its documents with its YAML library,
//! and two YAML libraries - even two versions of one - disagree about indentation, scalar folding,
//! quoting and how a non-ASCII character is escaped. Byte equality with that dump is therefore not
//! claimed, and not needed: the gate compares parsed documents ([`crate::proxy_drift`]), and this
//! writer exists so a rendered file is stable, readable and re-parsable.
//!
//! The subset is fixed and small:
//!
//! - a mapping is `key: value` per line, nested blocks indented two spaces;
//! - a sequence is one `- ` item per line, indented two spaces under the key that owns it;
//! - a scalar is written plain unless it would not read back as the same scalar, in which case it
//!   is double-quoted with `\\`, `\"`, `\n`, `\r`, `\t` and `\xNN` escapes;
//! - an empty mapping is `{}` and an empty sequence is `[]`;
//! - UTF-8 is written verbatim, never escaped;
//! - nothing is folded, so every scalar occupies exactly one line.
//!
//! Every one of those rules is a function of the value alone, so two renders of one document
//! produce one text.

use std::fmt::Write as _;

use crate::error::Error;
use crate::value::{Map, Value};

/// Write a document as YAML.
///
/// # Errors
///
/// [`Error::Json`] when the top-level value is not a mapping: a configuration file is a mapping.
pub fn dump(value: &Value) -> Result<String, Error> {
    if value.as_map().is_none() {
        return Err(Error::Json {
            detail: format!(
                "a configuration document is a mapping, not a {}",
                value.type_name()
            ),
        });
    }
    let mut out = String::new();
    write_mapping(value, &mut out, 0);
    Ok(out)
}

fn write_mapping(value: &Value, out: &mut String, indent: usize) {
    let Some(map) = value.as_map() else {
        return;
    };
    if map.is_empty() {
        out.push_str("{}\n");
        return;
    }
    write_entries(map, out, indent, false);
}

/// Write a mapping's entries, optionally starting on the line already in progress.
///
/// A sequence of one-key mappings is what a list of servers or ranges looks like, so the first entry
/// follows the `- ` marker instead of starting a new line: `- url: http://192.0.2.3:8010`.
fn write_entries(map: &Map, out: &mut String, indent: usize, inline_first: bool) {
    for (index, (key, inner)) in map.iter().enumerate() {
        if index > 0 || !inline_first {
            indent_by(out, indent);
        }
        write_scalar(key, out);
        match inner {
            Value::Map(nested) if !nested.is_empty() => {
                out.push_str(":\n");
                write_mapping(inner, out, indent + 2);
            }
            Value::Seq(items) if !items.is_empty() => {
                out.push_str(":\n");
                write_sequence(inner, out, indent + 2);
            }
            _ => {
                out.push_str(": ");
                write_inline(inner, out);
                out.push('\n');
            }
        }
    }
}

fn write_sequence(value: &Value, out: &mut String, indent: usize) {
    let Some(items) = value.as_seq() else {
        return;
    };
    for item in items {
        indent_by(out, indent);
        match item {
            Value::Map(map) if !map.is_empty() => {
                out.push_str("- ");
                write_entries(map, out, indent + 2, true);
            }
            Value::Seq(inner) if !inner.is_empty() => {
                out.push_str("-\n");
                write_sequence(item, out, indent + 2);
            }
            _ => {
                out.push_str("- ");
                write_inline(item, out);
                out.push('\n');
            }
        }
    }
}

fn indent_by(out: &mut String, width: usize) {
    for _ in 0..width {
        out.push(' ');
    }
}

fn write_inline(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => out.push_str(&number.text()),
        Value::Str(text) => write_scalar(text, out),
        Value::Seq(items) if items.is_empty() => out.push_str("[]"),
        Value::Map(map) if map.is_empty() => out.push_str("{}"),
        _ => out.push_str("{}"),
    }
}

fn write_scalar(text: &str, out: &mut String) {
    if plain_ok(text) {
        out.push_str(text);
        return;
    }
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn plain_ok(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    if text.starts_with(' ') || text.ends_with(' ') {
        return false;
    }
    if text
        .chars()
        .any(|c| c.is_control() || matches!(c, '"' | '\'' | '\\'))
    {
        return false;
    }
    // A colon only separates a key from a value when a space follows it or the scalar ends
    // there; a URL or a host:port keeps its colons plain.
    if text.starts_with([
        '-', '?', ':', ',', '[', ']', '{', '}', '&', '*', '!', '|', '>', '@', '`', '%', '#',
    ]) {
        return false;
    }
    if text.contains(['[', ']', '{', '}', ',', '#']) || text.contains(": ") || text.ends_with(':') {
        return false;
    }
    !reads_back_as_another_type(text)
}

fn reads_back_as_another_type(text: &str) -> bool {
    let lowered = text.to_ascii_lowercase();
    if matches!(
        lowered.as_str(),
        "true" | "false" | "yes" | "no" | "on" | "off" | "null" | "~"
    ) {
        return true;
    }
    text.parse::<f64>().is_ok() && !text.contains(['-', '+', 'e', 'E'])
}

#[cfg(test)]
mod tests {
    use super::dump;
    use crate::json::parse;
    use crate::value::Value;

    fn document(text: &str) -> Value {
        parse(text).expect("a document")
    }

    #[test]
    fn a_nested_document_is_indented_two_spaces_per_level() {
        let value = document(r#"{"a": {"b": 1}, "c": [1, 2]}"#);
        assert_eq!(
            dump(&value).expect("yaml"),
            "a:\n  b: 1\nc:\n  - 1\n  - 2\n"
        );
    }

    #[test]
    fn a_scalar_that_would_read_back_as_another_type_is_quoted() {
        let value = document(r#"{"a": "20", "b": "true", "c": "**/*", "d": ":80"}"#);
        assert_eq!(
            dump(&value).expect("yaml"),
            "a: \"20\"\nb: \"true\"\nc: \"**/*\"\nd: \":80\"\n"
        );
    }

    #[test]
    fn a_url_stays_plain_and_a_rule_does_not() {
        let value = document(r#"{"url": "http://127.0.0.1:8008", "rule": "Host(`a`)"}"#);
        assert_eq!(
            dump(&value).expect("yaml"),
            "url: http://127.0.0.1:8008\nrule: Host(`a`)\n"
        );
    }
}
