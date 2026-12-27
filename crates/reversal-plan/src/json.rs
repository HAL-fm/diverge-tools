//! A minimal JSON writer, so a receipt renders to the same bytes every time.
//!
//! This is not a parser and not a general JSON library. It renders the one document this crate
//! produces, in a declared key order, with an escape for every character JSON requires one for.
//! Nothing here depends on a map iteration order, so the bytes cannot move underneath the caller.

pub(crate) enum Json {
    Null,
    Number(f64),
    Text(String),
    Array(Vec<Self>),
    Object(Vec<(&'static str, Self)>),
}

impl Json {
    /// The document, rendered.
    pub(crate) fn render(&self) -> String {
        let mut out = String::new();
        self.write_into(&mut out);
        out
    }

    fn write_into(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Number(number) => out.push_str(&number.to_string()),
            Self::Text(text) => write_text(out, text),
            Self::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    item.write_into(out);
                }
                out.push(']');
            }
            Self::Object(fields) => {
                out.push('{');
                for (index, (key, value)) in fields.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    write_text(out, key);
                    out.push(':');
                    value.write_into(out);
                }
                out.push('}');
            }
        }
    }
}

/// A JSON string: quote, backslash and the control characters escaped, everything else verbatim.
///
/// Non-ASCII text is written as the UTF-8 it already is. A receipt is a log record, not a wire
/// format, and the reference wrote its receipts with a JSON encoder that does the same.
fn write_text(out: &mut String, text: &str) {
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
            other => {
                let code = u32::from(other);
                if code < 0x20 {
                    out.push_str("\\u00");
                    out.push(hex_digit(code >> 4));
                    out.push(hex_digit(code));
                } else {
                    out.push(other);
                }
            }
        }
    }
    out.push('"');
}

/// One lowercase hex digit.
///
/// A table rather than arithmetic: the value is masked to four bits before it arrives, and a match
/// keeps the conversion out of the code entirely, so there is no cast and no indexing here.
fn hex_digit(value: u32) -> char {
    match value & 0xf {
        0 => '0',
        1 => '1',
        2 => '2',
        3 => '3',
        4 => '4',
        5 => '5',
        6 => '6',
        7 => '7',
        8 => '8',
        9 => '9',
        10 => 'a',
        11 => 'b',
        12 => 'c',
        13 => 'd',
        14 => 'e',
        _ => 'f',
    }
}
