//! The state a transition starts from and returns.
//!
//! Everything the queue knows is a value here: the pending requests (oldest first), the answered
//! records, the relayed records and the send log. No file, no lock, no clock. An operation reads a
//! `State` and returns a new one, so [gotcha 10](crate#gotchas) - two writers in one process under a
//! lock file, and no protection at all across processes - is the caller's to solve, not this crate's.
//!
//! The state is checked when it is built: pending ids must be unique
//! ([`Refusal::QueueDuplicateId`]) and the send log must be ordered oldest first
//! ([`Refusal::SendLogUnordered`]). Both checks make the invariants the rest of the crate relies on
//! true by construction, so no operation has to search for a second entry with an id or for the
//! oldest send.

use crate::instant::Instant;
use crate::refusal::Refusal;
use crate::request::{Request, RequestId};

/// An answer, as it was recorded.
///
/// The five fields are the reference's (`server.py::call_tool`, lines 696-702), in its order: the
/// id, the answer, the request it answered, the client that answered and the subject it answered as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    id: RequestId,
    answer: String,
    request: Request,
    answered_by: String,
    answered_as: String,
}

impl Answered {
    /// A record, built by [`answer`](crate::answer()) after every gate has passed.
    #[must_use]
    pub fn new(
        id: RequestId,
        answer: impl Into<String>,
        request: Request,
        answered_by: impl Into<String>,
        answered_as: impl Into<String>,
    ) -> Self {
        Self {
            id,
            answer: answer.into(),
            request,
            answered_by: answered_by.into(),
            answered_as: answered_as.into(),
        }
    }

    /// The id of the request that was answered.
    #[must_use]
    pub fn id(&self) -> &RequestId {
        &self.id
    }

    /// The answer, exactly as the caller gave it.
    #[must_use]
    pub fn answer(&self) -> &str {
        &self.answer
    }

    /// The request, as it stood when it was answered.
    #[must_use]
    pub fn request(&self) -> &Request {
        &self.request
    }

    /// The client that answered.
    #[must_use]
    pub fn answered_by(&self) -> &str {
        &self.answered_by
    }

    /// The subject the client answered as.
    #[must_use]
    pub fn answered_as(&self) -> &str {
        &self.answered_as
    }
}

/// One answer the relay has already carried to the daemon.
///
/// The reference keeps three fields (`relay.py::writer`, lines 128-132), not the answer body: an id,
/// the client that answered and the subject it answered as. The id alone decides whether a later
/// pass forwards the answer again ([gotcha 9](crate#gotchas)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relayed {
    id: RequestId,
    answered_by: String,
    answered_as: String,
}

impl Relayed {
    /// A relayed record.
    #[must_use]
    pub fn new(
        id: RequestId,
        answered_by: impl Into<String>,
        answered_as: impl Into<String>,
    ) -> Self {
        Self {
            id,
            answered_by: answered_by.into(),
            answered_as: answered_as.into(),
        }
    }

    /// The id of the answer that was relayed.
    #[must_use]
    pub fn id(&self) -> &RequestId {
        &self.id
    }

    /// The client that answered, as the answer recorded it.
    #[must_use]
    pub fn answered_by(&self) -> &str {
        &self.answered_by
    }

    /// The subject it answered as.
    #[must_use]
    pub fn answered_as(&self) -> &str {
        &self.answered_as
    }
}

/// The queue, its history and its send log.
///
/// Built through [`State::from_parts`] or [`State::from_snapshot`], both of which check the
/// invariants, or through [`State::new`] for an empty one. Operations never mutate the state they are
/// given; they return a new one in a [`Transition`](crate::Transition).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct State {
    pending: Vec<Request>,
    answered: Vec<Answered>,
    relayed: Vec<Relayed>,
    sends: Vec<Instant>,
}

impl State {
    /// An empty state: nothing pending, nothing answered, nothing relayed, no sends.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A state from typed parts.
    ///
    /// Refused: two pending entries with one id ([`Refusal::QueueDuplicateId`]), which is the shape
    /// the reference can reach (`[d, d, e]`, measured) and this crate cannot; and a send log that is
    /// not ordered oldest first ([`Refusal::SendLogUnordered`]).
    pub fn from_parts(
        pending: Vec<Request>,
        answered: Vec<Answered>,
        relayed: Vec<Relayed>,
        sends: Vec<Instant>,
    ) -> Result<Self, Refusal> {
        let mut seen: Vec<&str> = Vec::new();
        for (position, request) in pending.iter().enumerate() {
            if seen.contains(&request.id().as_str()) {
                return Err(Refusal::QueueDuplicateId {
                    id: request.id().as_str().to_owned(),
                    position,
                });
            }
            seen.push(request.id().as_str());
        }
        let mut previous: Option<Instant> = None;
        for (position, send) in sends.iter().enumerate() {
            if let Some(earlier) = previous
                && send.is_before(earlier)
            {
                return Err(Refusal::SendLogUnordered { position });
            }
            previous = Some(*send);
        }
        Ok(Self::assembled(pending, answered, relayed, sends))
    }

    /// A state built by an operation that has already preserved the invariants.
    pub(crate) fn assembled(
        pending: Vec<Request>,
        answered: Vec<Answered>,
        relayed: Vec<Relayed>,
        sends: Vec<Instant>,
    ) -> Self {
        Self {
            pending,
            answered,
            relayed,
            sends,
        }
    }

    /// The pending requests, oldest first.
    #[must_use]
    pub fn pending(&self) -> &[Request] {
        &self.pending
    }

    /// The answered records, oldest first.
    #[must_use]
    pub fn answered(&self) -> &[Answered] {
        &self.answered
    }

    /// The relayed records, oldest first.
    #[must_use]
    pub fn relayed(&self) -> &[Relayed] {
        &self.relayed
    }

    /// The instants of the sends that have not yet left the sliding minute, oldest first.
    ///
    /// A state built from typed parts holds every send the caller recorded; entries older than a
    /// minute are dropped by the next send, not by this constructor.
    #[must_use]
    pub fn sends(&self) -> &[Instant] {
        &self.sends
    }
}
