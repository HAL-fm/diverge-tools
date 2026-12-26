//! Where remembered identifiers live, and the rule that decides which one is forgotten.
//!
//! [`EventLedger`] is the seam: one atomic operation, and everything about eviction stated as a
//! contract so that a durable implementation behind the same trait answers the same way.
//! [`MemoryLedger`] is the in-memory implementation the tests use, and it is not a simplification:
//! it holds the same first-in-first-out discipline and the same atomicity a database owes, so a test
//! that passes here is a statement about the contract.
//!
//! # Why first in, first out and not least recently used
//!
//! A recency-ordered ledger punishes quiet identifiers: an event that is redelivered once, an hour
//! later, has already been pushed out by a burst of unrelated traffic, while an event retrying every
//! second holds its place forever. Worse, the window becomes uncomputable from outside, because it
//! depends on a distribution of retries the caller does not control.
//!
//! Insertion order gives the caller a number instead. A duplicate does not move its identifier, so
//! the window only shrinks as other events are claimed, and [`Recorded::Known`] states exactly how
//! much of it is left.

use std::collections::VecDeque;
use std::sync::Mutex;

use crate::{Bound, LedgerError, Sequence};

/// What a ledger did with an identifier.
///
/// The store's answer, not the caller's: a ledger reports the two facts it knows - whether the
/// identifier was new, and what the sequence arithmetic says about it - and [`Claims`](crate::Claims)
/// turns that into "act" or "do not act". Keeping the vocabulary out of the store is what lets a
/// database implementation answer without knowing what the caller does with the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded {
    /// The identifier was not remembered; it is now.
    Fresh {
        /// The sequence it was remembered at.
        at: Sequence,
        /// The identifier forgotten to make room, when the ledger was already full.
        evicted: Option<String>,
    },
    /// The identifier was already remembered, and nothing was written.
    Known {
        /// The sequence of the claim that won it.
        first: Sequence,
        /// How many further distinct claims still protect it - see
        /// [`AlreadyClaimed::remaining`](crate::AlreadyClaimed::remaining).
        remaining: u64,
    },
}

/// Where remembered identifiers live.
///
/// # The contract
///
/// An implementation owes all five of these, and the crate's tests are written against them rather
/// than against [`MemoryLedger`]:
///
/// 1. **Atomicity.** `record` is atomic between deciding an identifier is new and remembering it.
///    Two callers claiming one identifier concurrently get exactly one [`Recorded::Fresh`]; a store
///    that cannot do this cannot implement this trait honestly.
/// 2. **One fresh answer per identifier.** For as long as an identifier is remembered, every claim
///    of it is [`Recorded::Known`] with the sequence of the claim that won it.
/// 3. **Bounded memory.** The store remembers at most [`EventLedger::bound`] identifiers and never
///    more: the bound is a promise about memory, not a target.
/// 4. **First in, first out by sequence.** When a fresh identifier arrives at a full store, the
///    identifier with the lowest sequence is forgotten. A duplicate does not move its identifier,
///    so the order is insertion order and never access order.
/// 5. **A stated window.** `remaining` on a [`Recorded::Known`] is the number of further distinct
///    claims after which that identifier will have been forgotten, computed as
///    `bound - remembered + position`, where `position` is 1 for the oldest remembered identifier.
///
/// Identifiers are compared byte for byte and never normalised. The store does not refuse an empty
/// identifier - [`Claims`](crate::Claims) does that before the store is asked - so an implementation
/// may store whatever it is handed.
pub trait EventLedger {
    /// Remember an identifier and report what was already known about it.
    ///
    /// # Errors
    ///
    /// [`LedgerError`] when the store cannot be read or written. A store that cannot answer must
    /// say so rather than answering [`Recorded::Fresh`], because "fresh" is permission to act.
    fn record(&self, event_id: &str) -> Result<Recorded, LedgerError>;

    /// How many identifiers this store remembers at most.
    fn bound(&self) -> Bound;

    /// How many identifiers this store remembers right now.
    fn remembered(&self) -> usize;
}

/// The in-memory default: a queue in insertion order and a mutex where a durable store owes a
/// unique constraint or a transaction.
///
/// One queue, no second index. A fresh claim is a push to the back; an eviction is a pop from the
/// front; a duplicate is a scan of the queue for the identifier. The scan is linear in the bound,
/// which is acceptable because the bound is a number the caller declared and chose to be small next
/// to the cost of the action it is guarding - and because the alternative, a second index kept in
/// step with the queue, is a second source of truth and a way for the two to disagree.
#[derive(Debug)]
pub struct MemoryLedger {
    bound: Bound,
    inner: Mutex<Held>,
}

#[derive(Debug)]
struct Held {
    /// Remembered identifiers, oldest first. The sequences here are a contiguous run: a fresh claim
    /// appends the next number and an eviction only ever removes the front.
    order: VecDeque<(Sequence, String)>,
    /// The sequence the next fresh claim will take.
    next: u64,
    /// How many identifiers this ledger has forgotten, for an operator reading a log.
    evicted: u64,
}

impl MemoryLedger {
    /// An empty ledger that remembers at most `bound` identifiers.
    #[must_use]
    pub fn new(bound: Bound) -> Self {
        Self {
            bound,
            inner: Mutex::new(Held {
                order: VecDeque::new(),
                next: Sequence::FIRST.value(),
                evicted: 0,
            }),
        }
    }

    /// How many identifiers this ledger has forgotten since it was made.
    ///
    /// A number that only grows: it is the count of times a fresh claim found the ledger full, and
    /// therefore the count of identifiers whose redelivery from here on would act again.
    ///
    /// # Panics
    ///
    /// Panics when the lock is poisoned, which means another thread panicked while holding it: the
    /// queue may be half-written and continuing would be worse than stopping.
    #[must_use]
    pub fn evictions(&self) -> u64 {
        self.inner
            .lock()
            .expect("the in-memory ledger's lock is not poisoned")
            .evicted
    }

    /// Every remembered identifier, oldest first, for a caller that wants to see the window.
    ///
    /// # Panics
    ///
    /// As [`MemoryLedger::evictions`].
    #[must_use]
    pub fn identifiers(&self) -> Vec<String> {
        self.inner
            .lock()
            .expect("the in-memory ledger's lock is not poisoned")
            .order
            .iter()
            .map(|(_, id)| id.clone())
            .collect()
    }
}

impl EventLedger for MemoryLedger {
    fn record(&self, event_id: &str) -> Result<Recorded, LedgerError> {
        let mut held = self
            .inner
            .lock()
            .map_err(|_| LedgerError::new("the in-memory ledger's lock is poisoned"))?;
        let capacity = self.bound.capacity();
        if let Some(position) = held.order.iter().position(|(_, id)| id == event_id) {
            let (first, _) = held.order[position];
            // `position` is a zero-based index, so this identifier sits at place `position + 1`
            // counting from the oldest, and the (capacity - remembered + position + 1)-th fresh
            // claim from here is the one that forgets it.
            let remaining = (capacity - held.order.len() + position + 1) as u64;
            return Ok(Recorded::Known { first, remaining });
        }
        // Taken before anything is written, so a ledger whose sequence space is exhausted refuses
        // rather than handing out a number it has already used.
        let at = Sequence::new(held.next);
        let next = held
            .next
            .checked_add(1)
            .ok_or_else(|| LedgerError::new("the ledger's sequence space is exhausted"))?;
        let mut evicted = None;
        if held.order.len() == capacity
            && let Some((_, forgotten)) = held.order.pop_front()
        {
            held.evicted = held.evicted.saturating_add(1);
            evicted = Some(forgotten);
        }
        held.order.push_back((at, event_id.to_owned()));
        held.next = next;
        Ok(Recorded::Fresh { at, evicted })
    }

    fn bound(&self) -> Bound {
        self.bound
    }

    fn remembered(&self) -> usize {
        // A count, not an answer: a poisoned lock (only reachable through a panic in code that is
        // not here) reports zero rather than panicking out of a diagnostic, and the next claim that
        // really needs the ledger refuses with the reason.
        self.inner
            .lock()
            .map(|held| held.order.len())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::{EventLedger, MemoryLedger};
    use crate::{Bound, LedgerError};

    // Not reachable through the public API: a ledger would have to grant 2^64 fresh claims first.
    // The path exists so that an exhausted counter refuses instead of reusing a sequence, and a
    // refusal that has never been run is a refusal nobody has checked.
    #[test]
    fn an_exhausted_sequence_space_refuses_rather_than_reusing_a_number() {
        let ledger = MemoryLedger::new(Bound::new(4).expect("a usable bound"));
        {
            let mut held = ledger.inner.lock().expect("an unpoisoned lock");
            held.next = u64::MAX;
        }
        let refused: Result<_, LedgerError> = ledger.record("evt-1");
        assert!(refused.is_err(), "expected a refusal");
        let error = refused.expect_err("it is an error");
        assert_eq!(error.message(), "the ledger's sequence space is exhausted");
        // Nothing was remembered by a claim that could not be numbered.
        assert_eq!(ledger.remembered(), 0);
    }
}
