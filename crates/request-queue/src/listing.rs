//! Listing what is waiting.
//!
//! Listing is open. The reference checks no actor at all for `requests_list`
//! (`server.py::call_tool`, lines 678-679), and a machine client or no caller at all can call it
//! (both measured). What this crate adds is that an expired request is not offered: it is reported
//! beside the live ones instead of among them ([gotcha 5](crate#gotchas)).

use crate::instant::Instant;
use crate::request::Request;
use crate::state::State;

/// What is waiting at one instant, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing<'a> {
    pending: Vec<&'a Request>,
    expired: Vec<&'a Request>,
}

impl<'a> Listing<'a> {
    /// The live requests, oldest first: insertion order is the meaning, so it is kept.
    #[must_use]
    pub fn pending(&self) -> &[&'a Request] {
        &self.pending
    }

    /// The requests that are spent but still stored, oldest first.
    ///
    /// The caller reports them, or drops them, or leaves them; the crate does not decide what an
    /// expired request is worth.
    #[must_use]
    pub fn expired(&self) -> &[&'a Request] {
        &self.expired
    }

    /// How many requests are live.
    #[must_use]
    pub fn count(&self) -> usize {
        self.pending.len()
    }

    /// How many requests are stored in total, live and spent.
    #[must_use]
    pub fn stored(&self) -> usize {
        self.pending.len().saturating_add(self.expired.len())
    }
}

/// What is waiting in `state` at `at`.
///
/// No actor is needed and none is read: listing is the one operation a caller with no identity may
/// perform. Order is the order the requests were queued in, never a sort.
#[must_use]
pub fn listing<'a>(state: &'a State, at: Instant) -> Listing<'a> {
    let mut pending = Vec::with_capacity(state.pending().len());
    let mut expired = Vec::new();
    for request in state.pending() {
        if request.is_spent(at) {
            expired.push(request);
        } else {
            pending.push(request);
        }
    }
    Listing { pending, expired }
}
