//! One frame of the daemon's request stream, as data.
//!
//! The reference's reader (`relay.py::reader`, lines 58-109) parses one JSON line at a time and
//! reacts to three shapes: a request to queue, a withdrawal, and an error it only logs. This module
//! turns the caller's parsed [`Value`] into a [`Frame`], and refuses the shapes the reference would
//! raise on - a frame that is not an object, a `request` that is not an object, a `withdrawn` value
//! that is not an object, an id that is not text ([gotcha 6](crate#gotchas): a malformed input is a
//! typed refusal, not an exception).

use crate::refusal::Refusal;
use crate::value::Value;

/// One block of a request's content.
///
/// Only a text block contributes to `asked`: the reference joins `block.get("text", "")` for blocks
/// that are objects with `type == "text"` (`relay.py::reader`, lines 85-89), so an image block and a
/// block that is not an object contribute nothing (measured: `["x", "y"]` become `"x y"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// A text block.
    Text(String),
    /// Any other block: an image, a file, or a value that is not an object.
    Other,
}

impl Block {
    /// A text block.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    /// A block that contributes nothing to `asked`.
    #[must_use]
    pub const fn other() -> Self {
        Self::Other
    }
}

/// A request to queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestFrame {
    id: Option<String>,
    blocks: Vec<Block>,
    from: Option<String>,
}

impl RequestFrame {
    /// A request frame from its three parts.
    ///
    /// `id: None` is a frame the reference would queue as `null`; this crate refuses it at
    /// [`enqueue`](crate::relay::enqueue) ([gotcha 3](crate#gotchas)). `from: None` is the
    /// reference's `unknown`.
    #[must_use]
    pub fn new(id: Option<String>, blocks: Vec<Block>, from: Option<String>) -> Self {
        Self { id, blocks, from }
    }

    /// The id the frame carries, when it carries one.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    /// Who asked, when the frame names a subject.
    #[must_use]
    pub fn from(&self) -> Option<&str> {
        self.from.as_deref()
    }

    /// What was asked: the text blocks joined with one space, in order, everything else ignored.
    #[must_use]
    pub fn asked(&self) -> String {
        let texts: Vec<&str> = self
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Text(text) => Some(text.as_str()),
                Block::Other => None,
            })
            .collect();
        texts.join(" ")
    }
}

/// One frame of the request stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// A request to queue.
    Request(RequestFrame),
    /// A request to withdraw, by id.
    ///
    /// `id: None` is a withdrawal that names nothing; the reference would remove every entry whose
    /// id is `null`, and this crate refuses it because no pending id can be absent.
    Withdrawn {
        /// The id to withdraw, when the frame carries one.
        id: Option<String>,
    },
    /// An error frame, which the caller logs; it changes nothing here.
    Error,
    /// A frame that is none of the three.
    Other,
}

impl Frame {
    /// Read one frame.
    ///
    /// The field names and the precedence are the reference's: `request` before `withdrawn` before
    /// `error` (`relay.py::reader`, lines 82-109).
    pub fn from_value(value: &Value) -> Result<Self, Refusal> {
        if !matches!(value, Value::Object(_)) {
            return Err(Refusal::FrameNotObject {
                found: value.kind(),
            });
        }
        if let Some(request) = value.get("request") {
            return Ok(Self::Request(read_request(request)?));
        }
        if let Some(withdrawn) = value.get("withdrawn") {
            if !matches!(withdrawn, Value::Object(_)) {
                return Err(Refusal::WithdrawnNotObject {
                    found: withdrawn.kind(),
                });
            }
            let id = match withdrawn.get("id") {
                None | Some(Value::Null) => None,
                Some(Value::Text(text)) => Some(text.clone()),
                Some(other) => {
                    return Err(Refusal::WithdrawnIdNotText {
                        found: other.kind(),
                    });
                }
            };
            return Ok(Self::Withdrawn { id });
        }
        if value.get("error").is_some() {
            return Ok(Self::Error);
        }
        Ok(Self::Other)
    }
}

/// The request inside a frame.
fn read_request(value: &Value) -> Result<RequestFrame, Refusal> {
    if !matches!(value, Value::Object(_)) {
        return Err(Refusal::RequestNotObject {
            found: value.kind(),
        });
    }
    let id = match value.get("id") {
        None | Some(Value::Null) => None,
        Some(Value::Text(text)) => Some(text.clone()),
        Some(other) => {
            return Err(Refusal::RequestIdNotText {
                found: other.kind(),
            });
        }
    };
    let blocks = match value.get("request") {
        Some(Value::Array(entries)) => entries
            .iter()
            .map(read_block)
            .collect::<Result<Vec<Block>, Refusal>>()?,
        Some(Value::Text(_))
        | Some(Value::Number(_))
        | Some(Value::Bool(_))
        | Some(Value::Null)
        | Some(Value::Object(_))
        | Some(Value::Other(_))
        | None => Vec::new(),
    };
    let from = match value.get("from") {
        None | Some(Value::Null) => None,
        Some(from) => {
            if !matches!(from, Value::Object(_)) {
                return Err(Refusal::FrameFieldNotObject {
                    field: "from",
                    found: from.kind(),
                });
            }
            match from.get("identity") {
                None | Some(Value::Null) => None,
                Some(identity) => {
                    if !matches!(identity, Value::Object(_)) {
                        return Err(Refusal::FrameFieldNotObject {
                            field: "identity",
                            found: identity.kind(),
                        });
                    }
                    match identity.get("subject") {
                        None | Some(Value::Null) => None,
                        Some(Value::Text(subject)) => Some(subject.clone()),
                        Some(other) => {
                            return Err(Refusal::FrameFieldNotText {
                                field: "subject",
                                found: other.kind(),
                            });
                        }
                    }
                }
            }
        }
    };
    Ok(RequestFrame::new(id, blocks, from))
}

/// One content block: text with `type == "text"`, everything else is other.
///
/// A text block whose `text` is absent contributes the empty string, which is what
/// `block.get("text", "")` inside a join does (`relay.py`, line 86); a text block whose `text` is
/// present but not text would raise inside that join, and is refused here (gotcha 6).
fn read_block(value: &Value) -> Result<Block, Refusal> {
    if !matches!(value, Value::Object(_)) {
        return Ok(Block::Other);
    }
    let is_text = matches!(value.get("type"), Some(Value::Text(kind)) if kind == "text");
    if !is_text {
        return Ok(Block::Other);
    }
    match value.get("text") {
        None => Ok(Block::Text(String::new())),
        Some(Value::Text(text)) => Ok(Block::Text(text.clone())),
        Some(other) => Err(Refusal::FrameFieldNotText {
            field: "text",
            found: other.kind(),
        }),
    }
}
