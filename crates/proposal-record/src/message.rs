//! A message split into a sender, a subject and a body.
//!
//! The reference's `parse_rfc822` (lines 56-69) is fourteen lines of standard library, and every pinned
//! vector comes from it: the separate header block is found either way round, the first occurrence
//! of a repeated header wins, header names match case-insensitively, a value keeps its inner colons
//! and the body is stripped at both ends but keeps its interior blank lines.
//!
//! Two behaviours are kept for parity and documented rather than fixed (gotcha 5):
//!
//! * a folded header's continuation line has no colon of its own, so it is **skipped** and the
//!   header keeps only its first line;
//! * a continuation line that happens to contain a colon is read as **a new header**, so a folded
//!   `Subject: a` / ` b: c` message gains a header called `b` and its subject stays `a`.
//!
//! Reading the message from a file or a mailbox is the caller's business; this crate is handed text.
//! The reference returns with no record and no error when a message cannot be read (lines 106-109);
//! that path has no analogue here because the reading already happened -- a caller that could not
//! read a message builds no [`Message`] and therefore no record.

use std::collections::BTreeMap;

/// The sender recorded when the message carries no `From` header.
pub const UNKNOWN_SENDER: &str = "unknown";

/// The query recorded when there is neither a body nor a subject.
pub const EMPTY_QUERY: &str = "(empty)";

/// A message, as the record needs it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Message {
    from: String,
    subject: String,
    body: String,
}

impl Message {
    /// Parse a message: headers, a blank line, then the body.
    ///
    /// Total: any text at all parses. An empty message has no sender, no subject and no body, and a
    /// message with no blank line is all headers.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let (headers, body) = split_block(text);
        let fields = headers_of(headers);
        Self {
            from: fields
                .get("from")
                .cloned()
                .unwrap_or_else(|| UNKNOWN_SENDER.to_owned()),
            subject: fields.get("subject").cloned().unwrap_or_default(),
            body: body.trim().to_owned(),
        }
    }

    /// Build a message from parts a caller parsed itself.
    ///
    /// The parts are used as given; only [`Message::query`] trims them, so a caller that keeps its
    /// own header parser gets the same query rule without this crate's line splitting.
    #[must_use]
    pub fn from_parts(from: &str, subject: &str, body: &str) -> Self {
        Self {
            from: from.to_owned(),
            subject: subject.to_owned(),
            body: body.to_owned(),
        }
    }

    /// The sender, or [`UNKNOWN_SENDER`].
    #[must_use]
    pub fn from(&self) -> &str {
        &self.from
    }

    /// The subject, empty when the message has none.
    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// The body, stripped at both ends.
    #[must_use]
    pub fn body(&self) -> &str {
        &self.body
    }

    /// What was asked: the body, else the subject, else [`EMPTY_QUERY`].
    ///
    /// The reference asks this as `meta["body"] or meta["subject"] or "(empty)"` (`process`, line
    /// 112), where the body has already been stripped -- so a body of nothing but whitespace is
    /// empty by the time it is tested, and falls back to the subject. The trim is repeated here so
    /// that a message built with [`Message::from_parts`] answers the same way.
    #[must_use]
    pub fn query(&self) -> &str {
        let body = self.body.trim();
        if !body.is_empty() {
            return body;
        }
        let subject = self.subject.trim();
        if !subject.is_empty() {
            return subject;
        }
        EMPTY_QUERY
    }

    /// Whether the message carries anything to ask about, whitespace not counting.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.body.trim().is_empty() && self.subject.trim().is_empty()
    }
}

/// The header block and the body, for either separator order.
///
/// The reference partitions on `\r\n\r\n`, and re-partitions on `\n\n` only when that left an empty
/// body (`parse_rfc822`, lines 57-60). That is why a CRLF header block with an LF separator works,
/// and why a message that ends at the separator has an empty body rather than a trailing newline.
fn split_block(text: &str) -> (&str, &str) {
    let (mut headers, mut body) = partition(text, "\r\n\r\n");
    if body.is_empty() && headers.contains("\n\n") {
        let split = partition(text, "\n\n");
        headers = split.0;
        body = split.1;
    }
    (headers, body)
}

/// `before` and `after` the first occurrence of `separator`; a text without one is all `before`.
fn partition<'a>(text: &'a str, separator: &str) -> (&'a str, &'a str) {
    match text.split_once(separator) {
        Some((before, after)) => (before, after),
        None => (text, ""),
    }
}

/// The first value of each header, keyed by the lowercased name.
///
/// First occurrence wins, which is the reference's `setdefault` (line 64) seen from the other side:
/// it appends every value and the record takes `[0]`. A line with no colon is skipped.
fn headers_of(headers: &str) -> BTreeMap<String, String> {
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    for line in lines(headers) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        fields
            .entry(name)
            .or_insert_with(|| value.trim().to_owned());
    }
    fields
}

/// The lines of a header block.
///
/// A line ends at CRLF, LF, CR, or one of the four ASCII separators a reader may have left behind
/// (`\x0b`, `\x0c`, `\x1c`, `\x1d`, `\x1e`), which is the set the reference's `splitlines` uses as
/// far as ASCII reaches. The Unicode separators (`U+0085`, `U+2028`, `U+2029`) are **not** treated
/// as line breaks here: no pinned vector uses one, and a header block that contains one is
/// malformed rather than folded. Every slice is taken through `str::get`, so no input can make this
/// read outside the text.
fn lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut start = 0_usize;
    let mut index = 0_usize;
    while let Some(byte) = bytes.get(index).copied() {
        if is_line_break(byte) {
            if let Some(line) = text.get(start..index) {
                out.push(line);
            }
            index = index.saturating_add(1);
            if byte == b'\r' && bytes.get(index) == Some(&b'\n') {
                index = index.saturating_add(1);
            }
            start = index;
        } else {
            index = index.saturating_add(1);
        }
    }
    if start < bytes.len()
        && let Some(line) = text.get(start..)
    {
        out.push(line);
    }
    out
}

fn is_line_break(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\r' | 0x0b | 0x0c | 0x1c | 0x1d | 0x1e)
}
