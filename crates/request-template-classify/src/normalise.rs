//! Normalising a raw request path to the template the edge looks up.
//!
//! The order is the reference's `normalise` (L77-89) and it is load bearing at every step:
//!
//! 1. split the path at the first `?` and keep the part before it -- **the query is discarded**;
//! 2. percent-decode **once**;
//! 3. replace runs of 8 or more hex digits with `{hex}`;
//! 4. replace runs of 24 or more token characters (`A-Z a-z 0-9 _ -`) with `{tok}`;
//! 5. replace runs of decimal digits with `{n}`;
//! 6. collapse a run of two or more `/` to one;
//! 7. return `/` if the result is empty.
//!
//! Steps 3-5 run in that order and each one sees the output of the one before it, so a 24-character
//! run made only of hex digits becomes `{hex}` and a 24-character run that contains a non-hex letter
//! becomes `{tok}`. A placeholder is never re-substituted: `{hex}` contains no digit, and `{tok}`
//! contains no run long enough to match again.

use crate::unicode::is_decimal_digit;

/// The placeholder a long hex run collapses to.
const HEX: &str = "{hex}";

/// The placeholder a long token run collapses to.
const TOKEN: &str = "{tok}";

/// The placeholder a digit run collapses to.
const NUMBER: &str = "{n}";

/// Normalise a raw request path to a template.
///
/// Total: every `&str` normalises to something, so there is no error type and no panic path.
///
/// # The empty result
///
/// An empty template becomes `/`, which is the reference baker's rule (L89: `return path or "/"`).
/// The edge template that consumes the same table does **not** map an empty result to `/` -- it
/// looks up the empty string and misses -- so a caller comparing this crate's output against a
/// table baked by the edge's own pass should expect the two to disagree on exactly one input: the
/// request whose normalised path is empty. That is a difference between the two callers, not a bug
/// here.
pub fn normalise(raw_path: &str) -> String {
    let path = match raw_path.split_once('?') {
        Some((before, _query)) => before,
        None => raw_path,
    };
    let decoded = percent_decode_once(path);
    let hexed = replace_runs(&decoded, HEX, 8, is_hex_digit);
    let tokened = replace_runs(&hexed, TOKEN, 24, is_token_char);
    let numbered = replace_runs(&tokened, NUMBER, 1, is_decimal_digit);
    let collapsed = replace_runs(&numbered, "/", 2, |character| character == '/');
    if collapsed.is_empty() {
        "/".to_owned()
    } else {
        collapsed
    }
}

/// Is this character one of `0-9 a-f A-F`?
fn is_hex_digit(character: char) -> bool {
    character.is_ascii_hexdigit()
}

/// Is this character one of `A-Z a-z 0-9 _ -`?
fn is_token_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_' || character == '-'
}

/// Replace every maximal run of `class` that is at least `minimum` characters long with `marker`.
///
/// A run that is too short is copied through unchanged, which is what makes a 23-character token
/// stay a 23-character token while a 24-character one becomes `{tok}`.
fn replace_runs(input: &str, marker: &str, minimum: usize, class: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut run = String::new();
    for character in input.chars() {
        if class(character) {
            run.push(character);
            continue;
        }
        flush_run(&mut out, &mut run, marker, minimum);
        out.push(character);
    }
    flush_run(&mut out, &mut run, marker, minimum);
    out
}

/// Write a finished run to the output, as the marker or as itself.
fn flush_run(out: &mut String, run: &mut String, marker: &str, minimum: usize) {
    if run.chars().count() >= minimum {
        out.push_str(marker);
    } else {
        out.push_str(run);
    }
    run.clear();
}

/// Percent-decode once, leaving an escape that is not two hex digits exactly as it was.
///
/// The decoded bytes are read as UTF-8 with invalid sequences replaced, which is what the
/// reference's decoder does by default. `+` is **not** a space: the reference decoded with the
/// query-string decoder's sibling, so a plus sign survives into the template.
fn percent_decode_once(text: &str) -> String {
    let source = text.as_bytes();
    let mut out = Vec::with_capacity(source.len());
    let mut index = 0;
    while let Some(&byte) = source.get(index) {
        if byte == b'%' {
            let high = source.get(index + 1).copied().and_then(hex_value);
            let low = source.get(index + 2).copied().and_then(hex_value);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high << 4) | low);
                index += 3;
                continue;
            }
        }
        out.push(byte);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The value of one hexadecimal digit.
fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
