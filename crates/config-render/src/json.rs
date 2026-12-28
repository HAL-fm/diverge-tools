//! A JSON reader and writer, and the deterministic JSON text a well-known document is published as.
//!
//! The crate has no serialisation dependency, so this module is the whole of it: a strict reader
//! that refuses what JSON refuses (trailing commas, single quotes, comments, control characters in
//! strings, a bareword, a number no `f64` can hold) and a writer that reproduces the reference's
//! output exactly - two-space indent, keys sorted, a trailing newline, non-ASCII escaped.
//!
//! Sorted keys are what makes the published bytes a function of the values: two runs over the same
//! records produce the same file, and a caller can compare a captured document with a rendered one
//! without having to normalise it first.
//!
//! The reader is bounded and never panics: it walks a byte slice with checked access, refuses a
//! document nested more than [`MAX_DEPTH`] deep, and reports the byte offset of what it refused.

use std::fmt::Write as _;

use crate::error::Error;
use crate::value::{Map, Number, Value};

/// The deepest a document may nest before the reader refuses it.
pub const MAX_DEPTH: usize = 64;

/// Parse a JSON document.
///
/// # Errors
///
/// [`Error::Json`] with a message naming the byte offset of what was refused.
pub fn parse(text: &str) -> Result<Value, Error> {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        position: 0,
    };
    parser.skip_space();
    let value = parser.value(0)?;
    parser.skip_space();
    if parser.position != parser.bytes.len() {
        return Err(parser.refuse("trailing text after the document"));
    }
    Ok(value)
}

/// Write a document as the reference published it: two-space indent, sorted keys, one trailing
/// newline.
#[must_use]
pub fn write(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out, 0);
    out.push('\n');
    out
}

/// Write a document without the trailing newline, for a line-by-line comparison.
#[must_use]
pub fn write_body(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out, 0);
    out
}

fn write_value(value: &Value, out: &mut String, indent: usize) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => out.push_str(&number.text()),
        Value::Str(text) => write_string(text, out),
        Value::Seq(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(",\n");
                }
                indent_by(out, indent + 2);
                write_value(item, out, indent + 2);
            }
            out.push('\n');
            indent_by(out, indent);
            out.push(']');
        }
        Value::Map(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut keys: Vec<&str> = map.keys().collect();
            keys.sort_unstable();
            out.push_str("{\n");
            for (index, key) in keys.iter().enumerate() {
                if index > 0 {
                    out.push_str(",\n");
                }
                indent_by(out, indent + 2);
                write_string(key, out);
                out.push_str(": ");
                if let Some(inner) = map.get(key) {
                    write_value(inner, out, indent + 2);
                }
            }
            out.push('\n');
            indent_by(out, indent);
            out.push('}');
        }
    }
}

fn indent_by(out: &mut String, width: usize) {
    for _ in 0..width {
        out.push(' ');
    }
}

fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => write_escaped(c, out),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_escaped(character: char, out: &mut String) {
    let code = character as u32;
    if code <= 0xffff {
        // Writing into a String cannot fail.
        let _ = write!(out, "\\u{code:04x}");
        return;
    }
    let offset = code - 0x1_0000;
    let high = 0xd800 + (offset >> 10);
    let low = 0xdc00 + (offset & 0x3ff);
    let _ = write!(out, "\\u{high:04x}\\u{low:04x}");
}

struct Parser<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.position += 1;
        Some(byte)
    }

    fn refuse(&self, detail: &str) -> Error {
        Error::Json {
            detail: format!("{detail} at byte {}", self.position),
        }
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.position += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        if depth > MAX_DEPTH {
            return Err(self.refuse("document nests too deeply"));
        }
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string().map(Value::Str),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'n') => self.literal("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.refuse("expected a value")),
            None => Err(self.refuse("expected a value, found the end")),
        }
    }

    fn literal(&mut self, text: &str, value: Value) -> Result<Value, Error> {
        let end = self.position.saturating_add(text.len());
        let found = self.bytes.get(self.position..end);
        if found == Some(text.as_bytes()) {
            self.position = end;
            Ok(value)
        } else {
            Err(self.refuse("expected a literal"))
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, Error> {
        self.bump();
        self.skip_space();
        let mut map = Map::new();
        if self.peek() == Some(b'}') {
            self.bump();
            return Ok(Value::Map(map));
        }
        loop {
            self.skip_space();
            if self.peek() != Some(b'"') {
                return Err(self.refuse("expected a key"));
            }
            let key = self.string()?;
            self.skip_space();
            if self.bump() != Some(b':') {
                return Err(self.refuse("expected ':'"));
            }
            self.skip_space();
            let value = self.value(depth + 1)?;
            if map.get(&key).is_some() {
                return Err(self.refuse(&format!("duplicate key {key:?}")));
            }
            map.set(key, value);
            self.skip_space();
            match self.bump() {
                Some(b',') => continue,
                Some(b'}') => return Ok(Value::Map(map)),
                _ => return Err(self.refuse("expected ',' or '}'")),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, Error> {
        self.bump();
        self.skip_space();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.bump();
            return Ok(Value::Seq(items));
        }
        loop {
            self.skip_space();
            items.push(self.value(depth + 1)?);
            self.skip_space();
            match self.bump() {
                Some(b',') => continue,
                Some(b']') => return Ok(Value::Seq(items)),
                _ => return Err(self.refuse("expected ',' or ']'")),
            }
        }
    }

    fn string(&mut self) -> Result<String, Error> {
        self.bump();
        let mut out = String::new();
        loop {
            let Some(byte) = self.bump() else {
                return Err(self.refuse("unterminated string"));
            };
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let Some(escape) = self.bump() else {
                        return Err(self.refuse("unterminated escape"));
                    };
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let character = self.unicode_escape()?;
                            out.push(character);
                        }
                        _ => return Err(self.refuse("unknown escape")),
                    }
                }
                byte if byte < 0x20 => {
                    return Err(self.refuse("raw control character in a string"));
                }
                _ => {
                    let start = self.position.saturating_sub(1);
                    let character = self.utf8_character(start)?;
                    out.push(character);
                    self.position = start.saturating_add(character.len_utf8());
                }
            }
        }
    }

    fn utf8_character(&self, start: usize) -> Result<char, Error> {
        let rest = self
            .bytes
            .get(start..)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|text| text.chars().next());
        rest.ok_or_else(|| self.refuse("string is not valid UTF-8"))
    }

    fn unicode_escape(&mut self) -> Result<char, Error> {
        let first = self.hex4()?;
        if (0xd800..0xdc00).contains(&first) {
            if self.bump() != Some(b'\\') || self.bump() != Some(b'u') {
                return Err(self.refuse("lone high surrogate"));
            }
            let second = self.hex4()?;
            if !(0xdc00..0xe000).contains(&second) {
                return Err(self.refuse("lone high surrogate"));
            }
            let code = 0x1_0000 + ((first - 0xd800) << 10) + (second - 0xdc00);
            return char::from_u32(code).ok_or_else(|| self.refuse("not a character"));
        }
        if (0xdc00..0xe000).contains(&first) {
            return Err(self.refuse("lone low surrogate"));
        }
        char::from_u32(first).ok_or_else(|| self.refuse("not a character"))
    }

    fn hex4(&mut self) -> Result<u32, Error> {
        let mut value = 0_u32;
        for _ in 0..4 {
            let Some(byte) = self.bump() else {
                return Err(self.refuse("short unicode escape"));
            };
            let digit = match byte {
                b'0'..=b'9' => u32::from(byte - b'0'),
                b'a'..=b'f' => u32::from(byte - b'a') + 10,
                b'A'..=b'F' => u32::from(byte - b'A') + 10,
                _ => return Err(self.refuse("not a hexadecimal digit")),
            };
            value = (value << 4) | digit;
        }
        Ok(value)
    }

    fn number(&mut self) -> Result<Value, Error> {
        let start = self.position;
        while matches!(
            self.peek(),
            Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        ) {
            self.position += 1;
        }
        let text = std::str::from_utf8(self.bytes.get(start..self.position).unwrap_or(&[]))
            .map_err(|_| self.refuse("number is not ASCII"))?;
        if !valid_number(text) {
            return Err(self.refuse("not a JSON number"));
        }
        let integral = !text.contains(['.', 'e', 'E']);
        if integral && let Ok(value) = text.parse::<i64>() {
            return Ok(Value::Number(Number::int(value)));
        }
        let value: f64 = text
            .parse()
            .map_err(|_| self.refuse("number does not fit a double"))?;
        Ok(Value::Number(Number::float(value)?))
    }
}

fn valid_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    if bytes.get(index) == Some(&b'-') {
        index += 1;
    }
    match bytes.get(index) {
        Some(b'0') => index += 1,
        Some(b'1'..=b'9') => {
            index += 1;
            while matches!(bytes.get(index), Some(b'0'..=b'9')) {
                index += 1;
            }
        }
        _ => return false,
    }
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        if !matches!(bytes.get(index), Some(b'0'..=b'9')) {
            return false;
        }
        while matches!(bytes.get(index), Some(b'0'..=b'9')) {
            index += 1;
        }
    }
    if matches!(bytes.get(index), Some(b'e' | b'E')) {
        index += 1;
        if matches!(bytes.get(index), Some(b'+' | b'-')) {
            index += 1;
        }
        if !matches!(bytes.get(index), Some(b'0'..=b'9')) {
            return false;
        }
        while matches!(bytes.get(index), Some(b'0'..=b'9')) {
            index += 1;
        }
    }
    index == bytes.len()
}

#[cfg(test)]
mod tests {
    use super::{parse, write};

    #[test]
    fn a_document_round_trips_through_the_writer() {
        let text = "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": \"x\"\n}\n";
        let value = parse(text).expect("a document");
        assert_eq!(write(&value), text);
    }

    #[test]
    fn keys_are_sorted_and_indent_is_two_spaces() {
        let value = parse(r#"{"b": 1, "a": {"d": true, "c": null}}"#).expect("a document");
        assert_eq!(
            write(&value),
            "{\n  \"a\": {\n    \"c\": null,\n    \"d\": true\n  },\n  \"b\": 1\n}\n"
        );
    }

    #[test]
    fn what_json_refuses_is_refused() {
        for text in [
            "{'a': 1}",
            "{\"a\": 1,}",
            "{\"a\": 01}",
            "{\"a\": NaN}",
            "nope",
            "{\"a\": 1} trailing",
            "{\"a\": \"\\q\"}",
            "{\"a\": \"\u{1}\"}",
        ] {
            let refused = parse(text).expect_err("a refused document");
            assert_eq!(refused.code(), "json-parse", "{text}");
        }
    }

    #[test]
    fn a_repeated_key_is_refused_rather_than_last_wins() {
        let refused = parse(r#"{"a": 1, "a": 2}"#).expect_err("a repeated key");
        assert_eq!(refused.code(), "json-parse");
    }

    #[test]
    fn a_non_ascii_string_is_escaped() {
        let value = parse("{\"a\": \"\u{e9}\"}").expect("a document");
        assert_eq!(write(&value), "{\n  \"a\": \"\\u00e9\"\n}\n");
    }
}
