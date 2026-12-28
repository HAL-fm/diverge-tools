//! Speaking into the one room.
//!
//! The reference's send handler (`server.py`, lines 399-440) checks the client, then the room, then
//! the text, then the rate limit, and only then builds the message. This module keeps that order and
//! returns a [`SendPlan`] instead of posting: the transport, the transaction id, the thread
//! relation and the HTML rendering stay with the caller.

use crate::actor::Speaker;
use crate::instant::{Instant, NANOS_PER_SECOND_WIDE};
use crate::policy::Policy;
use crate::refusal::Refusal;
use crate::state::State;
use crate::turn::{Outcome, Transition};

/// The sliding window the send limit is measured over.
pub const SEND_WINDOW_SECS: i64 = 60;

/// The same window in nanoseconds, as the wide integer the filter compares in.
const SEND_WINDOW_NANOS: i128 = 60 * NANOS_PER_SECOND_WIDE;

/// A request to speak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendRequest<'a> {
    /// The room asked for; `None` or the empty string means the policy's one room.
    pub room: Option<&'a str>,
    /// The text to send, trimmed at its ends before it is measured.
    pub text: &'a str,
}

impl<'a> SendRequest<'a> {
    /// A request to speak in `room`, or in the policy's room when `room` is `None` or empty.
    #[must_use]
    pub const fn new(room: Option<&'a str>, text: &'a str) -> Self {
        Self { room, text }
    }
}

/// A message the caller may post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendPlan {
    room: String,
    text: String,
}

impl SendPlan {
    /// The room to post in: always the policy's one room.
    #[must_use]
    pub fn room(&self) -> &str {
        &self.room
    }

    /// The text to post, trimmed at its ends.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Plan one message into the allowlisted room.
///
/// The client gate has already run: a [`Speaker`] exists only for a verified caller whose client the
/// send policy names, so a machine client cannot reach this function (the reference refuses one at
/// line 400, measured).
///
/// Refused, in the reference's order: no room configured ([`Refusal::NoRoomConfigured`]), a room that
/// is not the configured one ([`Refusal::RoomNotAllowlisted`], byte for byte, so a leading space
/// differs), text that is empty or only whitespace ([`Refusal::TextRequired`]), text longer than the
/// policy allows ([`Refusal::TextTooLong`], counted in characters as the reference's `len` is), and a
/// send beyond the limit ([`Refusal::RateLimited`]).
///
/// The window is sliding: an entry exactly sixty seconds old has left it, and the new send is then
/// recorded ([gotcha 8](crate#gotchas)). A refused send returns no state, so it records nothing; the
/// reference prunes its log while refusing (`server.py`, line 354 runs before the check), and that
/// pruning is deferred here to the next successful send. No decision changes, because the filter runs
/// before every use.
pub fn send(
    state: &State,
    _speaker: &Speaker,
    policy: &Policy,
    request: SendRequest<'_>,
    at: Instant,
) -> Result<Transition, Refusal> {
    let room = resolve_room(policy, request.room)?;
    let text = request.text.trim();
    if text.is_empty() {
        return Err(Refusal::TextRequired);
    }
    let found = text.chars().count();
    if found > policy.max_text() {
        return Err(Refusal::TextTooLong {
            limit: policy.max_text(),
            found,
        });
    }
    let kept: Vec<Instant> = state
        .sends()
        .iter()
        .copied()
        .filter(|recorded| inside_window(at, *recorded))
        .collect();
    if let Some(oldest) = kept.first()
        && kept.len() >= policy.send_limit()
    {
        return Err(Refusal::RateLimited {
            limit: policy.send_limit(),
            retry_after: retry_after(at, *oldest),
        });
    }
    let mut sends = kept;
    sends.push(at);
    let next = State::assembled(
        state.pending().to_vec(),
        state.answered().to_vec(),
        state.relayed().to_vec(),
        sends,
    );
    let plan = SendPlan {
        room: room.to_owned(),
        text: text.to_owned(),
    };
    Ok(Transition::new(next, Outcome::Sent(plan)))
}

/// The one room a send may name.
fn resolve_room<'a>(policy: &'a Policy, requested: Option<&str>) -> Result<&'a str, Refusal> {
    let Some(allowed) = policy.room() else {
        return Err(Refusal::NoRoomConfigured);
    };
    match requested {
        None | Some("") => Ok(allowed),
        Some(room) if room == allowed => Ok(allowed),
        Some(room) => Err(Refusal::RoomNotAllowlisted {
            room: room.to_owned(),
            allowed: allowed.to_owned(),
        }),
    }
}

/// Whether a recorded send is still inside the window at `at`.
///
/// The reference filters with `now - t < 60` (`server.py::_rate_limit`, line 354), so a send exactly
/// sixty seconds old is dropped and one a nanosecond younger is kept. The subtraction is exact in a
/// wide integer, so no supplied instant can overflow it.
fn inside_window(at: Instant, recorded: Instant) -> bool {
    at.as_nanos_wide() - recorded.as_nanos_wide() < SEND_WINDOW_NANOS
}

/// Whole seconds to wait, as the reference computes them: truncate the remaining part of the oldest
/// send's minute toward zero and add one. A recorded instant after `at` yields a wait beyond the
/// window rather than a negative number, which is also what the reference's arithmetic does.
fn retry_after(at: Instant, oldest: Instant) -> u64 {
    let elapsed = at.as_nanos_wide() - oldest.as_nanos_wide();
    let remaining = SEND_WINDOW_NANOS - elapsed;
    let whole = remaining / NANOS_PER_SECOND_WIDE;
    u64::try_from(whole.saturating_add(1)).unwrap_or(u64::MAX)
}
