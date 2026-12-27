//! Citations: three kinds, the order extraction returns them in, and the order a document needs.
//!
//! # What counts as a citation
//!
//! | kind | shape | terminates at |
//! |---|---|---|
//! | [`CitationKind::WebUrl`] | `http://` or `https://` followed by at least one character | whitespace, `)`, `]`, `"`, `'`, `>` |
//! | [`CitationKind::RoomUri`] | a scheme, `:room/`, then at least one character | the same |
//! | [`CitationKind::Urn`] | `urn:`, a namespace of 1 to 32 `A-Za-z0-9-` starting with `A-Za-z0-9`, `:`, then at least one character | the same |
//!
//! Each match drops a trailing `.`, `,` or `;` and nothing else, so a sentence's full stop does not
//! become part of the identifier while an identifier's own punctuation survives. The terminator set
//! is the reference's, which is why a URL inside parentheses ends where the parenthesis closes
//! rather than swallowing the rest of the line.
//!
//! # A room URI is a scheme and a room path, not a product
//!
//! The reference matched one room server's scheme literally. That scheme is a deployment's name for
//! its room server, so naming it here would put an estate word in a public crate and would accept
//! exactly one deployment's rooms. The rule here is the shape the reference's pattern described: any
//! scheme, then `:room/`, then the room's own path. A caller with rooms on two servers gets both, and
//! no crate carries the name of either.
//!
//! # Two orders, deliberately different
//!
//! [`extract_citations`] answers "what did this text cite", and its order is *grouped by kind*: web
//! URLs as they appear, then room URIs as they appear, then URNs as they appear, with a string that
//! was already emitted under an earlier kind skipped. That is the reference's order, and it is the
//! order a reader of the extraction sees.
//!
//! [`document_order`] answers "what does the document list", and its order is *sorted*: every
//! citation from the hypothesis and from every comment, deduplicated, in ascending byte order.
//! Sorting is what makes the document independent of the order comments arrived in and of the order
//! a comment's own citations were written in. The two orders are kept as two functions rather than
//! one with a flag, so neither can be mistaken for the other: they are different questions.

use std::collections::BTreeSet;

/// Which grammar a citation was recognised by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CitationKind {
    /// An `http` or `https` URL.
    WebUrl,
    /// A room path under a scheme, `<scheme>:room/<path>`.
    RoomUri,
    /// A uniform resource name, `urn:<namespace>:<rest>`.
    Urn,
}

impl CitationKind {
    /// The kind's name, for a log line or a test.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WebUrl => "web_url",
            Self::RoomUri => "room_uri",
            Self::Urn => "urn",
        }
    }
}

/// One citation, with the grammar that recognised it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Citation {
    /// The identifier as the text wrote it, with a trailing `.`, `,` or `;` dropped.
    pub text: String,
    /// Which grammar recognised it.
    pub kind: CitationKind,
}

impl Citation {
    /// A citation of `text` recognised by `kind`.
    #[must_use]
    pub fn new(text: impl Into<String>, kind: CitationKind) -> Self {
        Self {
            text: text.into(),
            kind,
        }
    }
}

/// Whether a character ends a citation.
fn terminates(character: char) -> bool {
    character.is_whitespace() || matches!(character, ')' | ']' | '"' | '\'' | '>')
}

/// The byte index just past the run of citation characters starting at `from`.
fn run_end(text: &str, from: usize) -> usize {
    for (offset, character) in text[from..].char_indices() {
        if terminates(character) {
            return from + offset;
        }
    }
    text.len()
}

/// Drop a trailing `.`, `,` or `;` from a match, and nothing else.
fn trimmed(text: &str) -> &str {
    text.trim_end_matches(['.', ',', ';'])
}

/// The end of a match that must not be empty.
fn non_empty_end(start: usize, end: usize) -> Option<usize> {
    if end > start { Some(end) } else { None }
}

/// Extract citations, grouped by kind: web URLs, then room URIs, then URNs.
///
/// Within a kind a match keeps the order it appears in. A string already emitted under an earlier
/// kind is skipped, so one identifier cited twice is one citation. A match that is only terminators
/// after trimming is not a match at all.
#[must_use]
pub fn extract_citations(text: &str) -> Vec<Citation> {
    let mut citations: Vec<Citation> = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();

    for (start, end) in web_urls(text) {
        let matched = trimmed(&text[start..end]);
        if matched.is_empty() {
            continue;
        }
        if seen.insert(matched) {
            citations.push(Citation::new(matched, CitationKind::WebUrl));
        }
    }
    for (start, end) in room_uris(text) {
        let matched = trimmed(&text[start..end]);
        if matched.is_empty() {
            continue;
        }
        if seen.insert(matched) {
            citations.push(Citation::new(matched, CitationKind::RoomUri));
        }
    }
    for (start, end) in urns(text) {
        let matched = trimmed(&text[start..end]);
        if matched.is_empty() {
            continue;
        }
        if seen.insert(matched) {
            citations.push(Citation::new(matched, CitationKind::Urn));
        }
    }
    citations
}

/// Every `http://` or `https://` run, left to right, non-overlapping.
fn web_urls(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut cursor = 0_usize;
    while cursor < text.len() {
        let rest = &text[cursor..];
        let Some(offset) = rest.find("http") else {
            break;
        };
        let start = cursor + offset;
        let after_scheme = if text[start..].starts_with("https://") {
            Some(start + "https://".len())
        } else if text[start..].starts_with("http://") {
            Some(start + "http://".len())
        } else {
            None
        };
        let Some(body) = after_scheme else {
            cursor = start + 1;
            continue;
        };
        let end = run_end(text, body);
        match non_empty_end(body, end) {
            Some(end) => {
                found.push((start, end));
                cursor = end;
            }
            None => cursor = body,
        }
    }
    found
}

/// Every `<scheme>:room/<path>` run, left to right, non-overlapping.
fn room_uris(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut cursor = 0_usize;
    while cursor < text.len() {
        let Some(offset) = text[cursor..].find(":room/") else {
            break;
        };
        let marker = cursor + offset;
        // Walk back over the scheme: `[A-Za-z][A-Za-z0-9+.-]*`.
        let mut start = marker;
        for (index, character) in text[..marker].char_indices().rev() {
            if character.is_ascii_alphanumeric() || matches!(character, '+' | '.' | '-') {
                start = index;
            } else {
                break;
            }
        }
        // The walk takes every scheme byte, including the digits, dots, pluses and dashes that the
        // grammar only allows after the first character. Text like `-chat:room/x` therefore walked
        // back over the dash and then failed the first-character test, dropping a citation whose
        // scheme is plainly `chat`. Skip those leading bytes so the scheme starts at its first letter;
        // if no letter follows, the candidate is genuinely empty and stays invalid.
        while start < marker {
            let byte = text.as_bytes()[start];
            if byte.is_ascii_alphabetic() {
                break;
            }
            start += 1;
        }
        let scheme = &text[start..marker];
        let valid_scheme = scheme
            .bytes()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
            && start >= cursor;
        let body = marker + ":room/".len();
        let end = run_end(text, body);
        if !valid_scheme {
            cursor = marker + 1;
            continue;
        }
        match non_empty_end(body, end) {
            Some(end) => {
                found.push((start, end));
                cursor = end;
            }
            None => cursor = body,
        }
    }
    found
}

/// Every `urn:<namespace>:<rest>` run, left to right, non-overlapping.
fn urns(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut cursor = 0_usize;
    while cursor < text.len() {
        let Some(offset) = text[cursor..].find("urn:") else {
            break;
        };
        let start = cursor + offset;
        let after_scheme = start + "urn:".len();
        let Some(namespace_len) = namespace_length(&text[after_scheme..]) else {
            cursor = after_scheme;
            continue;
        };
        let body = after_scheme + namespace_len + 1;
        let end = run_end(text, body);
        match non_empty_end(body, end) {
            Some(end) => {
                found.push((start, end));
                cursor = end;
            }
            None => cursor = body,
        }
    }
    found
}

/// The length of a URN namespace at the start of `text`, and the colon that follows it.
///
/// `None` when the namespace is empty, longer than 32 characters, does not start with an
/// alphanumeric, holds a character outside `A-Za-z0-9-`, or is not followed by a colon.
fn namespace_length(text: &str) -> Option<usize> {
    let mut length = 0_usize;
    for (index, character) in text.char_indices() {
        let acceptable = if index == 0 {
            character.is_ascii_alphanumeric()
        } else {
            character.is_ascii_alphanumeric() || character == '-'
        };
        if acceptable {
            length += 1;
            if length > 32 {
                return None;
            }
            continue;
        }
        if character == ':' && length > 0 {
            return Some(length);
        }
        return None;
    }
    None
}

/// The document's citation order: deduplicated, ascending byte order.
///
/// This is the order a rendered document lists citations in, and it is not the order
/// [`extract_citations`] returns: see the module documentation for why the two questions are kept
/// apart.
#[must_use]
pub fn document_order<'a>(citations: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut unique: BTreeSet<&'a str> = BTreeSet::new();
    for citation in citations {
        if !citation.is_empty() {
            unique.insert(citation);
        }
    }
    unique.into_iter().map(str::to_owned).collect()
}
