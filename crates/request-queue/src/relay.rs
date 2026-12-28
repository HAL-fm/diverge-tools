//! The relay's two directions: a frame into the queue, an answer out of it.
//!
//! The reference's reader (`relay.py::reader`, lines 58-109) appends a request unless an entry with
//! its id is already pending, writes the placeholder expiry, and keeps the newest two hundred; its
//! writer (`relay.py::writer`, lines 112-140) forwards every answered record whose id is not in the
//! relayed list, records three fields per forwarded answer, and keeps the newest five hundred. Both
//! are state transitions here, and both say what they dropped or refused instead of dropping it
//! silently.

use crate::frame::RequestFrame;
use crate::policy::Policy;
use crate::refusal::Refusal;
use crate::request::{Expiry, Request, RequestId};
use crate::state::{Relayed, State};
use crate::turn::{Outcome, Transition};

/// One answer, ready to be written to the daemon's request stream.
///
/// The caller writes it as `{"id": ..., "response": [{"type": "text", "text": ...}]}`, which is the
/// reference's frame (`relay.py::writer`, lines 121-124); the crate does not serialise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerFrame {
    id: RequestId,
    text: String,
}

impl AnswerFrame {
    /// The id of the request this answers.
    #[must_use]
    pub fn id(&self) -> &RequestId {
        &self.id
    }

    /// The answer's text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// The answers one pass would forward, and the records it would keep.
///
/// The reference writes each frame and appends its record inside the same loop, and a write that
/// raises breaks out before the record is appended (`relay.py::writer`, lines 125-137), so the
/// answer is retried on the next pass. [`RelayPlan::commit`] reproduces that: it records only the
/// frames the caller reports it wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayPlan {
    frames: Vec<AnswerFrame>,
    records: Vec<Relayed>,
    keep: usize,
}

impl RelayPlan {
    /// The frames to write, in the order the answers were recorded.
    #[must_use]
    pub fn frames(&self) -> &[AnswerFrame] {
        &self.frames
    }

    /// The records that correspond to the frames, one for one and in the same order.
    #[must_use]
    pub fn records(&self) -> &[Relayed] {
        &self.records
    }

    /// Whether this pass has nothing to forward.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// The state after the caller wrote `written` frames, in order.
    ///
    /// The records for the first `written` frames are appended to the relayed list and the list is
    /// trimmed to the caller's cap, keeping the newest. When the plan is empty nothing is touched,
    /// which is the reference's `if fresh` guard (line 138). When the plan is not empty the list is
    /// trimmed even if no frame was written, also as the reference does; the caller cannot observe a
    /// difference, because every commit trims.
    ///
    /// Refused: more frames reported written than the plan holds
    /// ([`Refusal::WrittenBeyondPlan`]).
    pub fn commit(&self, state: &State, written: usize) -> Result<State, Refusal> {
        if written > self.frames.len() {
            return Err(Refusal::WrittenBeyondPlan {
                written,
                planned: self.frames.len(),
            });
        }
        if self.frames.is_empty() {
            return Ok(state.clone());
        }
        let mut relayed = state.relayed().to_vec();
        relayed.extend(self.records.iter().take(written).cloned());
        let keep_from = relayed.len().saturating_sub(self.keep);
        let kept: Vec<Relayed> = relayed.into_iter().skip(keep_from).collect();
        Ok(State::assembled(
            state.pending().to_vec(),
            state.answered().to_vec(),
            kept,
            state.sends().to_vec(),
        ))
    }
}

/// Queue one request frame.
///
/// Refused, where the reference is silent or raises: a frame with no id or an empty one
/// ([`Refusal::RequestIdMissing`]); a request already pending ([`Refusal::RequestIdPending`], the
/// reference skips it and queues the other frames, measured as `[a, b]` for frames `a, b, a`); a
/// request already answered ([`Refusal::RequestIdAnswered`], which the reference would queue again
/// and then answer a second time); and a policy whose queue cap is zero, which
/// [`Policy::from_spec`] has already refused.
///
/// The request is queued with no expiry ([`Expiry::Never`]), which is the reference's placeholder.
/// When the cap is reached the oldest requests are dropped and returned
/// ([`Outcome::Queued::dropped`]) so the caller can record them: the reference drops them inside
/// `pending[-200:]` and says nothing ([gotcha 7](crate#gotchas)).
pub fn enqueue(
    state: &State,
    frame: &RequestFrame,
    policy: &Policy,
) -> Result<Transition, Refusal> {
    let Some(text) = frame.id() else {
        return Err(Refusal::RequestIdMissing);
    };
    let id = RequestId::new(text)?;
    if state.pending().iter().any(|request| request.id() == &id) {
        return Err(Refusal::RequestIdPending {
            id: id.as_str().to_owned(),
        });
    }
    if state.answered().iter().any(|record| record.id() == &id) {
        return Err(Refusal::RequestIdAnswered {
            id: id.as_str().to_owned(),
        });
    }
    let request = Request::new(
        id.clone(),
        frame.from().unwrap_or("unknown"),
        frame.asked(),
        Expiry::Never,
    );
    let mut pending = state.pending().to_vec();
    pending.push(request);
    let keep_from = pending.len().saturating_sub(policy.queue_cap());
    let dropped: Vec<Request> = pending.iter().take(keep_from).cloned().collect();
    let kept: Vec<Request> = pending.into_iter().skip(keep_from).collect();
    let next = State::assembled(
        kept,
        state.answered().to_vec(),
        state.relayed().to_vec(),
        state.sends().to_vec(),
    );
    Ok(Transition::new(next, Outcome::Queued { id, dropped }))
}

/// Withdraw every pending request with `id`.
///
/// Refused when nothing pending carries the id ([`Refusal::NoPendingRequest`]); the reference saves
/// the unchanged list and logs the withdrawal, so a caller that wants to ignore an unknown
/// withdrawal can match that code and carry on.
///
/// The reference removes every entry whose id equals the withdrawn one (`relay.py::reader`, lines
/// 102-107). Pending ids are unique here, so that is one entry; the count is reported anyway
/// ([`Outcome::Withdrawn::removed`]).
pub fn withdraw(state: &State, id: &RequestId) -> Result<Transition, Refusal> {
    let removed = state
        .pending()
        .iter()
        .filter(|request| request.id() == id)
        .count();
    if removed == 0 {
        return Err(Refusal::NoPendingRequest {
            id: id.as_str().to_owned(),
        });
    }
    let pending: Vec<Request> = state
        .pending()
        .iter()
        .filter(|request| request.id() != id)
        .cloned()
        .collect();
    let next = State::assembled(
        pending,
        state.answered().to_vec(),
        state.relayed().to_vec(),
        state.sends().to_vec(),
    );
    Ok(Transition::new(
        next,
        Outcome::Withdrawn {
            id: id.clone(),
            removed,
        },
    ))
}

/// The answers the next pass would forward.
///
/// Every answered record whose id is not already relayed becomes a frame and a record, in the order
/// the answers were recorded. The set of relayed ids is read once, at the start, so two answered
/// records with one id are both forwarded in one pass, which is what the reference's comprehension
/// does (`relay.py::writer`, lines 118-119). An answer whose id is already relayed is never forwarded
/// again ([gotcha 9](crate#gotchas): the set is keyed by id, so a second answer for a relayed request
/// is lost).
#[must_use]
pub fn forward(state: &State, policy: &Policy) -> RelayPlan {
    let done: Vec<&str> = state
        .relayed()
        .iter()
        .map(|record| record.id().as_str())
        .collect();
    let mut frames = Vec::new();
    let mut records = Vec::new();
    for answered in state.answered() {
        if done.contains(&answered.id().as_str()) {
            continue;
        }
        frames.push(AnswerFrame {
            id: answered.id().clone(),
            text: answered.answer().to_owned(),
        });
        records.push(Relayed::new(
            answered.id().clone(),
            answered.answered_by(),
            answered.answered_as(),
        ));
    }
    RelayPlan {
        frames,
        records,
        keep: policy.relayed_cap(),
    }
}
