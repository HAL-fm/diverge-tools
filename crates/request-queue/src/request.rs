//! A pending request, its id, and the instant it stops being offered.
//!
//! An id is a non-empty string, and that is enforced by the type: the reference queues a frame with
//! no id as `null` and then answers it (`relay.py::reader`, lines 84-99; `server.py::call_tool`,
//! lines 680-704, matched with `==`), which is [gotcha 3](crate#gotchas). Expiry is a value, not a
//! string: a request either never expires or expires at an instant the caller supplies.

use std::fmt;

use crate::instant::Instant;
use crate::refusal::Refusal;

/// A request's identifier: a non-empty string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(String);

impl RequestId {
    /// An id, refused when it is empty.
    ///
    /// An id is compared as text and only as text: a stored number `5` is not the id `"5"`
    /// (measured against the reference, whose `==` distinguishes them).
    pub fn new(text: &str) -> Result<Self, Refusal> {
        if text.is_empty() {
            return Err(Refusal::RequestIdMissing);
        }
        Ok(Self(text.to_owned()))
    }

    /// The id's text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// When a request stops being offered.
///
/// The reference never reads the field: a request that expired in 2000 is listed and answered
/// (measured), because the relay only ever writes the placeholder text `when the asker gives up`
/// (`relay.py::reader`, line 98). Here `Never` is that placeholder as a value, and `At` is an
/// instant the caller supplies, judged against an instant the caller supplies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expiry {
    /// The request does not expire: no expiry, or the policy's placeholder text.
    Never,
    /// The request expires at this instant, which is the first instant it is no longer offered.
    At(Instant),
}

impl Expiry {
    /// An expiry at an instant.
    #[must_use]
    pub const fn at(instant: Instant) -> Self {
        Self::At(instant)
    }

    /// Whether the request is spent at `at`.
    ///
    /// A request exactly at its expiry is spent, which is the convention
    /// [`request-play`](https://docs.rs/request-play) uses for the same word: the expiry is the
    /// first instant the request is no longer admitted.
    #[must_use]
    pub const fn is_spent(self, at: Instant) -> bool {
        match self {
            Self::Never => false,
            Self::At(expires) => at.is_at_or_after(expires),
        }
    }

    /// The instant this expiry names, when it names one.
    #[must_use]
    pub const fn instant(self) -> Option<Instant> {
        match self {
            Self::Never => None,
            Self::At(expires) => Some(expires),
        }
    }
}

/// One pending request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    id: RequestId,
    from: String,
    asked: String,
    expires: Expiry,
}

impl Request {
    /// A request from its four parts.
    ///
    /// `from` and `asked` are kept exactly as given, including empty; the relay writes `unknown` for
    /// a frame that names no sender (`relay.py::reader`, line 96) and the empty string for a frame
    /// with no text blocks (line 85), and that choice is the caller's, not this crate's.
    #[must_use]
    pub fn new(
        id: RequestId,
        from: impl Into<String>,
        asked: impl Into<String>,
        expires: Expiry,
    ) -> Self {
        Self {
            id,
            from: from.into(),
            asked: asked.into(),
            expires,
        }
    }

    /// The request's id.
    #[must_use]
    pub fn id(&self) -> &RequestId {
        &self.id
    }

    /// Who asked, as the relay recorded it.
    #[must_use]
    pub fn from(&self) -> &str {
        &self.from
    }

    /// What was asked, as the relay joined its text blocks.
    #[must_use]
    pub fn asked(&self) -> &str {
        &self.asked
    }

    /// When the request stops being offered.
    #[must_use]
    pub const fn expires(&self) -> Expiry {
        self.expires
    }

    /// Whether the request is spent at `at`.
    #[must_use]
    pub const fn is_spent(&self, at: Instant) -> bool {
        self.expires.is_spent(at)
    }
}
