//! The serialised message: server headers, headers, a blank line, then the contents.
//!
//! [`Payload::render`] is `serialize_message` (`shim.py`, line 40) restated. The reference builds
//! one list of lines, appends the empty line, appends the contents, and joins with `"\r\n"`
//! (line 53):
//!
//! ```python
//! lines.append("")
//! lines.append(contents)
//! return "\r\n".join(lines)
//! ```
//!
//! Two consequences are kept as they are, because they are the format and not a fault in it:
//!
//! - The line breaks between headers are CRLF while the contents keep whatever line breaks they
//!   arrived with (`shim.py`, line 52 appends the contents as one line). Delivering a body of
//!   `"a\nb\r\nc"` therefore writes `b"\r\na\nb\r\nc"`, measured. This is
//!   [gotcha 7](crate#gotchas).
//! - An empty message still renders one line break, because the blank line is always appended:
//!   the whole body may be `"\r\n"` (measured).

use crate::header::{CRLF, Header};

/// One inbound message: the headers the server stamped on it, the headers it was sent with, and
/// its contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    server_headers: Vec<Header>,
    headers: Vec<Header>,
    contents: String,
}

impl Payload {
    /// A message, with each header already validated.
    #[must_use]
    pub fn new(server_headers: Vec<Header>, headers: Vec<Header>, contents: &str) -> Self {
        Self {
            server_headers,
            headers,
            contents: contents.to_owned(),
        }
    }

    /// A message with no headers and no contents, which renders as one line break.
    ///
    /// The reference reaches the same value three ways, each measured: no `message` field, a null
    /// `message`, and null `headers` and `contents` all render `"\r\n"` (`shim.py`, lines 41-43).
    #[must_use]
    pub fn empty() -> Self {
        Self {
            server_headers: Vec::new(),
            headers: Vec::new(),
            contents: String::new(),
        }
    }

    /// The headers the receiving server stamped on the message, in arrival order.
    #[must_use]
    pub fn server_headers(&self) -> &[Header] {
        &self.server_headers
    }

    /// The headers the sender wrote, in arrival order.
    #[must_use]
    pub fn headers(&self) -> &[Header] {
        &self.headers
    }

    /// The contents, exactly as they arrived.
    #[must_use]
    pub fn contents(&self) -> &str {
        &self.contents
    }

    /// The message as RFC 822 text: every line of every header, a blank line, then the contents.
    ///
    /// Header order is the order the headers arrived in, server headers first, and nothing is
    /// sorted, folded, re-encoded or deduplicated: two identical headers render twice.
    #[must_use]
    pub fn render(&self) -> String {
        let mut text = String::new();
        for header in self.server_headers.iter().chain(self.headers.iter()) {
            text.push_str(&header.line());
            text.push_str(CRLF);
        }
        text.push_str(CRLF);
        text.push_str(&self.contents);
        text
    }

    /// How many bytes [`bytes`](Self::bytes) will produce, without producing them.
    ///
    /// This is what a size limit is checked against: the bytes a caller writes, not the number of
    /// characters in them, so a body of multi-byte characters is measured at its real cost.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        let mut size = CRLF.len() + self.contents.len();
        for header in self.server_headers.iter().chain(self.headers.iter()) {
            size += header.name().len() + 2 + header.value().len() + CRLF.len();
        }
        size
    }

    /// The message as the bytes a caller writes, which is [`render`](Self::render) in UTF-8.
    ///
    /// The reference writes with `encoding="utf-8", newline=""` (`shim.py`, line 63), so the text
    /// is written as it stands and no line break is translated on the way out. Measured: contents
    /// `"a\nb\r\nc"` produce exactly `b"\r\na\nb\r\nc"`.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        self.render().into_bytes()
    }
}
