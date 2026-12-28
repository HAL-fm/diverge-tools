//! The result of an operation: the next state, and what it recorded or planned.
//!
//! An operation is a function from one state to the next. It never mutates the state it is given, so
//! a caller that holds the old value still holds it, and a refused operation returns a [`Refusal`](crate::Refusal)
//! instead of a [`Transition`] - there is no next state at all, which is why a refusal cannot leave a
//! queue half-changed.

use crate::request::{Request, RequestId};
use crate::send::SendPlan;
use crate::state::State;

/// A state and what the operation did to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    next: State,
    outcome: Outcome,
}

impl Transition {
    /// A transition, built by an operation that has produced both halves.
    pub(crate) const fn new(next: State, outcome: Outcome) -> Self {
        Self { next, outcome }
    }

    /// The state after the operation.
    #[must_use]
    pub const fn state(&self) -> &State {
        &self.next
    }

    /// What the operation recorded or planned.
    #[must_use]
    pub const fn outcome(&self) -> &Outcome {
        &self.outcome
    }

    /// The state after the operation, owned.
    #[must_use]
    pub fn into_state(self) -> State {
        self.next
    }
}

/// What one operation did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// A request was queued.
    Queued {
        /// The id it was queued under.
        id: RequestId,
        /// The requests the cap dropped to make room, oldest first and possibly empty.
        dropped: Vec<Request>,
    },
    /// A request was removed because its asker withdrew it.
    Withdrawn {
        /// The id that was withdrawn.
        id: RequestId,
        /// How many pending entries were removed.
        removed: usize,
    },
    /// A request was answered and left the queue.
    Answered {
        /// The id that was answered.
        id: RequestId,
        /// How many requests remain pending.
        remaining: usize,
    },
    /// A message was planned.
    Sent(SendPlan),
}
