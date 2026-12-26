//! Frontmatter extraction: the block this crate accepts, and every way a block is refused.
//!
//! # What a block is
//!
//! A document that carries frontmatter starts with a line that is exactly `---` at the first byte.
//! The block ends at the next line that is exactly `---` or `...`, and everything after that line is
//! the body. A document that does not open with the delimiter has no block, and a block that is
//! never closed is refused rather than read to the end of the document: an unterminated block means
//! the author's intent about where the frontmatter stops is unknown, and guessing it is the same as
//! inventing a schema.
//!
//! # The accepted subset
//!
//! The block is a flat mapping, not a general YAML document. That is a decision, not a limitation
//! that went unnoticed:
//!
//! - `key: value` at the first column. The key is `A-Za-z0-9`, `_`, `-` and `.`, and the colon is
//!   followed by a space, a tab or the end of the line.
//! - A value is a plain scalar, a double-quoted scalar (with `\\`, `\"`, `\n` and `\t`), or a
//!   single-quoted scalar (`''` is one literal quote). A `#` is a comment only on a line whose first
//!   non-space character is `#`; inside a value it is part of the value.
//! - `key:` with nothing after it is [`RawValue::Absent`] - a null, kept distinct from an empty
//!   quoted string, because a schema that treats the two the same has a default hiding in it.
//! - A block list is one or more indented `- item` lines directly below the key. A blank line or a
//!   comment between the key and its items ends the list, so an item that follows a gap is refused
//!   rather than attached to a key three lines above it.
//! - Nested mappings, flow collections (`[a, b]`, `{a: b}`), block scalars (`|`, `>`), anchors,
//!   aliases and tags are refused. Each of them is a way to write a value whose shape a flat schema
//!   cannot see, and a gate that does not understand a value has to refuse it rather than pass it
//!   through as text.
//!
//! # Nothing is coerced
//!
//! Extraction does not decide what a value means. It records what the block wrote, with the key's
//! line number, and [`crate::Schema`] judges the value against a declared type. A key written twice
//! is [`crate::Error::DuplicateKey`] at extraction time: the block would be ambiguous about the
//! value before any schema had an opinion about it.

use crate::Error;

/// The line that opens a frontmatter block.
pub const OPEN: &str = "---";

/// The lines that close one.
pub const CLOSE: [&str; 2] = ["---", "..."];

/// One item of a block list: its value, and the line it was written on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The scalar, with any quoting and escapes already resolved.
    pub value: String,
    /// The 1-based document line the item is on.
    pub line: usize,
}

/// One value as the block wrote it, before any schema has judged it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawValue {
    /// A key with no value at all. A null is not an empty string and not a default.
    Absent,
    /// A scalar, with any quoting and escapes already resolved.
    Scalar(String),
    /// A block list, in the order the block wrote it.
    List(Vec<Item>),
}

/// One entry of a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The key, without its colon.
    pub key: String,
    /// The value as the block wrote it.
    pub value: RawValue,
    /// The 1-based document line the key is on.
    pub line: usize,
}

/// A document's frontmatter block, and the body that follows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frontmatter {
    /// The entries, in the order the block wrote them.
    pub entries: Vec<Entry>,
    /// Everything after the closing line, as the document wrote it.
    pub body: String,
    /// The 1-based document line the body starts on.
    pub body_line: usize,
}

impl Frontmatter {
    /// The entry for a key, in document order.
    #[must_use]
    pub fn entry(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.key == key)
    }
}

/// The lines of a document, with a trailing carriage return removed from each.
fn lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|line| match line.strip_suffix('\r') {
            Some(stripped) => stripped,
            None => line,
        })
        .collect()
}

/// Extract the frontmatter block and the body that follows it.
///
/// # Errors
///
/// [`Error::MissingFrontmatter`] when the document does not open with the delimiter,
/// [`Error::UnterminatedFrontmatter`] when it opens one and never closes it, and
/// [`Error::MalformedFrontmatter`] or [`Error::DuplicateKey`] for a block this crate does not
/// accept.
pub fn extract(text: &str) -> Result<Frontmatter, Error> {
    let lines = lines(text);
    let Some(first) = lines.first() else {
        return Err(Error::MissingFrontmatter);
    };
    if *first != OPEN {
        return Err(Error::MissingFrontmatter);
    }
    let Some(end) = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| CLOSE.contains(line))
        .map(|(index, _)| index)
    else {
        return Err(Error::UnterminatedFrontmatter { opened: 1 });
    };

    let mut entries: Vec<Entry> = Vec::new();
    // The entry a following list item belongs to, when the entry's value is still absent.
    let mut pending: Option<usize> = None;
    for (index, line) in lines.iter().enumerate().take(end).skip(1) {
        let number = index + 1;
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            pending = None;
            continue;
        }
        if let Some(item) = item_text(trimmed) {
            if !line.starts_with([' ', '\t']) {
                return Err(Error::MalformedFrontmatter {
                    line: number,
                    detail: "a list item is indented under its key".to_owned(),
                });
            }
            let Some(target) = pending else {
                return Err(Error::MalformedFrontmatter {
                    line: number,
                    detail: "a list item with no key directly above it".to_owned(),
                });
            };
            let Some(item) = scalar_value(item, number, true)? else {
                return Err(Error::MalformedFrontmatter {
                    line: number,
                    detail: "a list item is a scalar and this one is empty".to_owned(),
                });
            };
            let Some(entry) = entries.get_mut(target) else {
                return Err(Error::MalformedFrontmatter {
                    line: number,
                    detail: "a list item with no key directly above it".to_owned(),
                });
            };
            if matches!(entry.value, RawValue::Absent) {
                entry.value = RawValue::List(vec![Item {
                    value: item,
                    line: number,
                }]);
            } else if let RawValue::List(items) = &mut entry.value {
                items.push(Item {
                    value: item,
                    line: number,
                });
            } else {
                return Err(Error::MalformedFrontmatter {
                    line: number,
                    detail: "a list item under a key that already holds a scalar".to_owned(),
                });
            }
            continue;
        }
        if line.starts_with([' ', '\t']) {
            return Err(Error::MalformedFrontmatter {
                line: number,
                detail: "a nested mapping is not part of the accepted subset; a key starts at the \
                         first column"
                    .to_owned(),
            });
        }
        let Some((key, rest)) = split_key(line) else {
            return Err(Error::MalformedFrontmatter {
                line: number,
                detail:
                    "a frontmatter line is `key: value`, and this line has no colon followed by \
                         a space"
                        .to_owned(),
            });
        };
        if !is_key(key) {
            return Err(Error::MalformedFrontmatter {
                line: number,
                detail: format!(
                    "{key:?} is not a key name; a key is A-Za-z0-9, `_`, `-` and `.` with no spaces"
                ),
            });
        }
        if let Some(first) = entries.iter().find(|entry| entry.key == key) {
            return Err(Error::DuplicateKey {
                key: key.to_owned(),
                first_line: first.line,
                second_line: number,
            });
        }
        let value = parse_value(rest, number)?;
        pending = if matches!(value, RawValue::Absent) {
            Some(entries.len())
        } else {
            None
        };
        entries.push(Entry {
            key: key.to_owned(),
            value,
            line: number,
        });
    }

    Ok(Frontmatter {
        entries,
        body: lines[end + 1..].join("\n"),
        body_line: end + 2,
    })
}

/// The text of a list item, when a line is one.
fn item_text(trimmed: &str) -> Option<&str> {
    if trimmed == "-" {
        return Some("");
    }
    trimmed.strip_prefix("- ")
}

/// Split a key line at the first colon that ends the key, returning the key and the rest.
fn split_key(line: &str) -> Option<(&str, &str)> {
    let bytes = line.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b':' && matches!(bytes.get(index + 1), None | Some(b' ' | b'\t')) {
            return Some((&line[..index], &line[index + 1..]));
        }
    }
    None
}

/// Whether a string is a key name.
fn is_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

/// Parse the value part of a key line.
fn parse_value(rest: &str, line: usize) -> Result<RawValue, Error> {
    match scalar_value(rest.trim(), line, false)? {
        None => Ok(RawValue::Absent),
        Some(text) => Ok(RawValue::Scalar(text)),
    }
}

/// One scalar, or nothing at all.
fn scalar_value(text: &str, line: usize, item: bool) -> Result<Option<String>, Error> {
    if text.is_empty() {
        return Ok(None);
    }
    let mut characters = text.chars();
    match characters.next() {
        Some('"') => double_quoted(text, line).map(Some),
        Some('\'') => single_quoted(text, line).map(Some),
        Some(first) => {
            if matches!(first, '[' | ']' | '{' | '}') {
                return Err(Error::MalformedFrontmatter {
                    line,
                    detail: "a flow collection is not part of the accepted subset; write a block \
                             list"
                        .to_owned(),
                });
            }
            if matches!(first, '|' | '>') {
                return Err(Error::MalformedFrontmatter {
                    line,
                    detail: "a block scalar is not part of the accepted subset; write a quoted \
                             scalar"
                        .to_owned(),
                });
            }
            if matches!(first, '&' | '*' | '!') {
                return Err(Error::MalformedFrontmatter {
                    line,
                    detail: "an anchor, alias or tag is not part of the accepted subset; a value \
                             is written where it is read"
                        .to_owned(),
                });
            }
            if item && text.contains(": ") {
                return Err(Error::MalformedFrontmatter {
                    line,
                    detail: "a list item is a scalar, not a nested mapping".to_owned(),
                });
            }
            Ok(Some(text.to_owned()))
        }
        None => Ok(None),
    }
}

/// Parse a double-quoted scalar, resolving the escapes the subset defines.
fn double_quoted(text: &str, line: usize) -> Result<String, Error> {
    let unterminated = || Error::MalformedFrontmatter {
        line,
        detail: format!("the double-quoted value {text} is not closed"),
    };
    let mut out = String::with_capacity(text.len());
    let mut closed = false;
    let mut characters = text.char_indices();
    // The opening quote; `scalar` has already seen it.
    let _opening = characters.next();
    while let Some((index, character)) = characters.next() {
        match character {
            '"' => {
                if index + 1 != text.len() {
                    return Err(Error::MalformedFrontmatter {
                        line,
                        detail: format!(
                            "the double-quoted value {text} carries text after its closing quote"
                        ),
                    });
                }
                closed = true;
                break;
            }
            '\\' => {
                let Some((_, escaped)) = characters.next() else {
                    return Err(unterminated());
                };
                match escaped {
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    other => {
                        return Err(Error::MalformedFrontmatter {
                            line,
                            detail: format!(
                                "the escape \\{other} is not one the block format defines"
                            ),
                        });
                    }
                }
            }
            other => out.push(other),
        }
    }
    if closed { Ok(out) } else { Err(unterminated()) }
}

/// Parse a single-quoted scalar, where `''` is one literal quote.
fn single_quoted(text: &str, line: usize) -> Result<String, Error> {
    if text.len() < 2 || !text.ends_with('\'') {
        return Err(Error::MalformedFrontmatter {
            line,
            detail: format!("the single-quoted value {text} is not closed"),
        });
    }
    let mut out = String::with_capacity(text.len());
    let mut characters = text[1..text.len() - 1].chars();
    while let Some(character) = characters.next() {
        if character == '\'' && characters.next() != Some('\'') {
            return Err(Error::MalformedFrontmatter {
                line,
                detail: format!(
                    "the single-quoted value {text} carries text after its closing quote"
                ),
            });
        }
        out.push(character);
    }
    Ok(out)
}
