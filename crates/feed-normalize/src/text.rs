//! Untrusted HTML in, plain text out, and an explicit statement of what that does not buy you.
//!
//! [`extract`] is the only place remote markup enters this crate. It is fed a status body or a post
//! body written by somebody else, and it returns text. It is deliberately *not* a regular expression
//! over `<[^>]+>`: that shape lets content through, because an attribute value may contain the
//! bracket the expression stops at, and a script or style body has no brackets in it at all. The
//! reference did exactly that, and `tests/vectors/reference.json` records its answers beside this
//! crate's on the same line:
//!
//! ```text
//! <a title="x > y">z</a>   reference: y">z   this crate: z
//! <script>alert(1)</script>tail   reference: alert(1)tail   this crate: tail
//! ```
//!
//! # What it guarantees
//!
//! 1. **No tag survives.** A construct that begins like markup is consumed to its end, and its
//!    brackets and its attributes are dropped. That holds for a tag whose attribute holds a `>`, for
//!    a closing tag written `</p >`, for a comment, and for a declaration.
//! 2. **A construct that never closes is neutralised, not printed.** An unterminated tag, comment or
//!    script body drops the rest of the input, and [`Text::dropped_tail`] says so. The alternative,
//!    printing what follows an unclosed `<`, hands the caller the inside of a tag it could not read.
//! 3. **A script or style body is not text.** Everything up to the matching close tag is dropped.
//!    Neither is prose, and both are where markup hides from a bracket scanner.
//! 4. **A `<` that starts nothing is text and stays.** `a < b` keeps its bracket, because dropping it
//!    would be inventing meaning the source did not write. A literal `<` can never re-enter the
//!    scanner: tags are removed in one pass before entities are decoded.
//! 5. **Entities are decoded once, left to right, and never rescanned.** `&amp;lt;` becomes `&lt;`
//!    and stops there. The reference replaced over the whole string repeatedly, so `&amp;lt;` came
//!    out as `<`; a decoded `<` is a character, not a tag, but a single pass is the rule that makes
//!    that true by construction rather than by argument.
//! 6. **It is a single pass, not a fixed point.** `&amp;lt;` comes out as `&lt;`, which is text
//!    that looks like an entity; running the pass again would decode it again. There is no reason to
//!    run it twice, and a caller that does is asking for its own text to be reinterpreted.
//! 7. **The result is text.** Only `<br>` and `</p>` contribute a break - one newline and two - every
//!    other tag contributes nothing, runs of three or more newlines collapse to two, and the result
//!    is trimmed. That is the reference's rendering, kept so a recorded vector still means something.
//!
//! # What it does not guarantee
//!
//! - **It is not a sanitizer for re-publication.** The output is text that may contain `<`, `&`,
//!   quotes and control-free but otherwise arbitrary characters. A caller that puts it back inside
//!   an HTML page must escape it first. This crate produces a *value to read*, not a *string to
//!   render*.
//! - **It does not decode every entity.** Only the seven named entities the reference decoded
//!   (`&amp;`, `&lt;`, `&gt;`, `&quot;`, `&#39;`, `&apos;`, `&nbsp;`) plus numeric references are
//!   decoded. Anything else stays as written, which is a character, not a failure.
//! - **It does not validate the document.** Nesting is not tracked, a stray `</div>` is not an
//!   error, and the input is not required to be well formed. It is one pass over a hostile string,
//!   and the only decision it makes is what is text and what is not.
//! - **It does not bound the size of what it returns**, beyond the size of what it was given.

/// The text a body projects to, and whether a construct consumed the rest of the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    /// The text: tags removed, entity references decoded once, whitespace collapsed and trimmed.
    pub text: String,
    /// A tag, comment or script body was opened and never closed, so the tail was dropped.
    ///
    /// The text before the construct is still returned. A caller that wants to treat such a body as
    /// unusable rather than partial can test this flag; a caller that only wants clean text can
    /// ignore it, because nothing from the unread region is in `text`.
    pub dropped_tail: bool,
}

impl Text {
    /// The text, dropping the flag.
    #[must_use]
    pub fn into_text(self) -> String {
        self.text
    }
}

/// Flatten one body to text.
///
/// The returned [`Text`] carries the flag described in the module documentation; [`strip_html`] is
/// the same pass for a caller that only wants the string.
#[must_use]
pub fn extract(raw: &str) -> Text {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut dropped_tail = false;
    let mut at = 0_usize;

    while at < bytes.len() {
        if bytes[at] != b'<' {
            let start = at;
            while at < bytes.len() && bytes[at] != b'<' {
                at += 1;
            }
            out.push_str(&raw[start..at]);
            continue;
        }

        match read_construct(bytes, at) {
            Construct::Literal => {
                out.push('<');
                at += 1;
            }
            Construct::Comment { end } => match end {
                Some(next) => at = next,
                None => {
                    dropped_tail = true;
                    at = bytes.len();
                }
            },
            Construct::Declaration => match scan_to_close(bytes, at + 2) {
                Some(next) => at = next,
                None => {
                    dropped_tail = true;
                    at = bytes.len();
                }
            },
            Construct::StartTag { name_end, end } => {
                let Some(next) = end else {
                    dropped_tail = true;
                    at = bytes.len();
                    continue;
                };
                let name = &bytes[at + 1..name_end];
                if name.eq_ignore_ascii_case(b"br") {
                    out.push('\n');
                } else if name.eq_ignore_ascii_case(b"script")
                    || name.eq_ignore_ascii_case(b"style")
                {
                    match find_close_tag(bytes, next, name) {
                        Some(close_at) => at = close_at,
                        None => {
                            dropped_tail = true;
                            at = bytes.len();
                        }
                    }
                    continue;
                }
                at = next;
            }
            Construct::EndTag { name_end, end } => {
                let Some(next) = end else {
                    dropped_tail = true;
                    at = bytes.len();
                    continue;
                };
                if bytes[at + 2..name_end].eq_ignore_ascii_case(b"p") {
                    out.push_str("\n\n");
                }
                at = next;
            }
        }
    }

    Text {
        text: collapse(&decode_entities(&out)),
        dropped_tail,
    }
}

/// Flatten one body to text, discarding the flag [`extract`] returns.
#[must_use]
pub fn strip_html(raw: &str) -> String {
    extract(raw).text
}

enum Construct {
    /// A `<` that does not begin markup; it is text.
    Literal,
    /// `<!--` through the closing `-->`, or to the end of the input.
    Comment {
        /// The index just past the comment, when one was closed.
        end: Option<usize>,
    },
    /// `<!` through `>`, respecting quoted attribute values.
    Declaration,
    /// `<name ...>`, with the end of the name and the end of the tag.
    StartTag {
        /// The index just past the tag name.
        name_end: usize,
        /// The index just past the tag, when it closed.
        end: Option<usize>,
    },
    /// `</name ...>`, with the end of the name and the end of the tag.
    EndTag {
        /// The index just past the tag name.
        name_end: usize,
        /// The index just past the tag, when it closed.
        end: Option<usize>,
    },
}

fn read_construct(bytes: &[u8], at: usize) -> Construct {
    let next = at + 1;
    if next >= bytes.len() {
        return Construct::Literal;
    }
    match bytes[next] {
        b'!' if bytes[next..].starts_with(b"!--") => Construct::Comment {
            end: find(bytes, next + 3, b"-->").map(|found| found + 3),
        },
        b'!' | b'?' => Construct::Declaration,
        b'/' => {
            let name_start = next + 1;
            let Some(name_end) = tag_name_end(bytes, name_start) else {
                return Construct::Literal;
            };
            Construct::EndTag {
                name_end,
                end: scan_to_close(bytes, name_end),
            }
        }
        _ => {
            let Some(name_end) = tag_name_end(bytes, next) else {
                return Construct::Literal;
            };
            Construct::StartTag {
                name_end,
                end: scan_to_close(bytes, name_end),
            }
        }
    }
}

/// The end of a tag name: ASCII letters, digits and `-`, at least one letter to begin.
fn tag_name_end(bytes: &[u8], start: usize) -> Option<usize> {
    if start >= bytes.len() || !bytes[start].is_ascii_alphabetic() {
        return None;
    }
    let mut at = start;
    while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'-') {
        at += 1;
    }
    Some(at)
}

/// The index just past the `>` that closes a tag opened before `from`, or `None` at the end of input.
///
/// A `>` inside a quoted attribute value does not close the tag, which is the whole reason this is a
/// scan and not a search.
fn scan_to_close(bytes: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    let mut quote: Option<u8> = None;
    while at < bytes.len() {
        let byte = bytes[at];
        match quote {
            Some(open) => {
                if byte == open {
                    quote = None;
                }
            }
            None => match byte {
                b'"' | b'\'' => quote = Some(byte),
                b'>' => return Some(at + 1),
                _ => {}
            },
        }
        at += 1;
    }
    None
}

/// The index just past the `</name ...>` that closes a script or style body.
fn find_close_tag(bytes: &[u8], from: usize, name: &[u8]) -> Option<usize> {
    let mut at = from;
    while at + 2 < bytes.len() {
        if bytes[at] == b'<' && bytes[at + 1] == b'/' {
            let mut cursor = at + 2;
            if cursor + name.len() <= bytes.len()
                && bytes[cursor..cursor + name.len()].eq_ignore_ascii_case(name)
            {
                cursor += name.len();
                while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                    cursor += 1;
                }
                if cursor < bytes.len() && bytes[cursor] == b'>' {
                    return Some(cursor + 1);
                }
            }
        }
        at += 1;
    }
    None
}

fn find(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    let last = haystack.len() - needle.len();
    let mut at = from;
    while at <= last {
        if haystack[at..at + needle.len()] == *needle {
            return Some(at);
        }
        at += 1;
    }
    None
}

/// The named entities the reference decoded, in its exact spelling.
const NAMED: [(&[u8], char); 7] = [
    (b"amp;", '&'),
    (b"lt;", '<'),
    (b"gt;", '>'),
    (b"quot;", '"'),
    (b"#39;", '\''),
    (b"apos;", '\''),
    (b"nbsp;", ' '),
];

/// Decode entity references in one left-to-right pass. Produced text is never rescanned.
fn decode_entities(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut at = 0_usize;
    while at < bytes.len() {
        if bytes[at] != b'&' {
            let start = at;
            while at < bytes.len() && bytes[at] != b'&' {
                at += 1;
            }
            out.push_str(&raw[start..at]);
            continue;
        }
        match entity_width(bytes, at + 1) {
            Some((consumed, character)) => {
                out.push(character);
                at += 1 + consumed;
            }
            None => {
                out.push('&');
                at += 1;
            }
        }
    }
    out
}

/// Match one entity body at `from`, returning how many bytes it covers and what it decodes to.
fn entity_width(bytes: &[u8], from: usize) -> Option<(usize, char)> {
    for (name, character) in NAMED {
        if bytes[from..].starts_with(name) {
            return Some((name.len(), character));
        }
    }
    if from >= bytes.len() || bytes[from] != b'#' {
        return None;
    }
    let mut at = from + 1;
    let radix = if at < bytes.len() && (bytes[at] == b'x' || bytes[at] == b'X') {
        at += 1;
        16
    } else {
        10
    };
    let digits_start = at;
    let mut value = 0_u32;
    while at < bytes.len() && at - digits_start < 7 {
        let digit = match bytes[at] {
            byte @ b'0'..=b'9' => u32::from(byte - b'0'),
            byte @ b'a'..=b'f' if radix == 16 => u32::from(byte - b'a') + 10,
            byte @ b'A'..=b'F' if radix == 16 => u32::from(byte - b'A') + 10,
            _ => break,
        };
        value = value * radix + digit;
        at += 1;
    }
    if at == digits_start || at >= bytes.len() || bytes[at] != b';' {
        return None;
    }
    Some((at + 1 - from, char::from_u32(value)?))
}

/// Collapse runs of three or more newlines to two, then trim.
fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut newlines = 0_usize;
    for character in text.chars() {
        if character == '\n' {
            newlines += 1;
            if newlines <= 2 {
                out.push('\n');
            }
        } else {
            newlines = 0;
            out.push(character);
        }
    }
    out.trim().to_owned()
}
