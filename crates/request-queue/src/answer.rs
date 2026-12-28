//! Answering one pending request.
//!
//! The reference's `requests_answer` branch (`server.py::call_tool`, lines 680-704) checks the
//! client, finds the first pending entry whose id equals the one given, removes every entry with
//! that id, and appends a record carrying the request, the client and the subject. This module keeps
//! that order - gate, match, remove, record - and refuses at the two places the reference cannot:
//! an answer to a request that has expired ([gotcha 5](crate#gotchas)) and an answer that is empty
//! ([gotcha 4](crate#gotchas)).

use crate::actor::Answerer;
use crate::instant::Instant;
use crate::refusal::Refusal;
use crate::request::{Expiry, RequestId};
use crate::state::{Answered, State};
use crate::turn::{Outcome, Transition};

/// Answer the pending request `id`.
///
/// The client gate has already run: an [`Answerer`] exists only for a verified caller whose client
/// the policy names, so the reference's first check (a machine client is refused before the queue is
/// read, lines 681-687) cannot be reached late here.
///
/// Refused: no pending request with that id ([`Refusal::NoPendingRequest`], message
/// `no pending request with id 'r1'`, as the reference raises), a request that has expired
/// ([`Refusal::RequestExpired`]), and an empty answer ([`Refusal::AnswerEmpty`]). A whitespace-only
/// answer is an answer and is recorded exactly as given, which is what the reference does.
pub fn answer(
    state: &State,
    answerer: &Answerer,
    id: &RequestId,
    text: &str,
    at: Instant,
) -> Result<Transition, Refusal> {
    let Some((position, request)) = state
        .pending()
        .iter()
        .enumerate()
        .find(|(_, pending)| pending.id() == id)
    else {
        return Err(Refusal::NoPendingRequest {
            id: id.as_str().to_owned(),
        });
    };
    if let Expiry::At(expires) = request.expires()
        && at.is_at_or_after(expires)
    {
        return Err(Refusal::RequestExpired {
            id: id.as_str().to_owned(),
            expires,
        });
    }
    if text.is_empty() {
        return Err(Refusal::AnswerEmpty);
    }
    let remaining: Vec<_> = state
        .pending()
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != position)
        .map(|(_, pending)| pending.clone())
        .collect();
    let record = Answered::new(
        id.clone(),
        text,
        request.clone(),
        answerer.client(),
        answerer.subject(),
    );
    let mut answered = state.answered().to_vec();
    answered.push(record);
    let next = State::assembled(
        remaining,
        answered,
        state.relayed().to_vec(),
        state.sends().to_vec(),
    );
    let outcome = Outcome::Answered {
        id: id.clone(),
        remaining: next.pending().len(),
    };
    Ok(Transition::new(next, outcome))
}
