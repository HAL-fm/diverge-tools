//! Ledger state as data: the rows a caller persists, and the check that reads them.
//!
//! The ledger holds no file, no socket and no clock. Its state arrives from the caller and leaves
//! again as a value; persisting it is the caller's business. That is why a restart, a second
//! process, or a state carried between hosts is the same code path as first use.
//!
//! # The rows, and why they are a set
//!
//! A state is three things: the numbers that are live, keyed by subject; the numbers that were
//! released, keyed by number and naming the subject that held it; and a counter. The counter is a
//! **hint and never a truth**. It is read as a lower bound so that a state merged from two stores
//! cannot hand out a number that is already live, and it is lifted past every live and every
//! released number whenever an allocation is made. That is what makes a released number unable to
//! come back through a stale counter.
//!
//! Rows arrive as vectors in whatever order the caller read them - a directory listing, a table
//! scan - and the crate sorts them before it looks at anything. Two calls with the same rows in
//! different orders are the same state, and [`check`] proves it by selecting a fault from the set
//! rather than from the first row it met.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::Refusal;

/// One number that was released, and the subject that held it when it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Burn {
    subject: String,
    index: u32,
}

impl Burn {
    /// The record of one release.
    #[must_use]
    pub fn new(subject: impl Into<String>, index: u32) -> Self {
        Self {
            subject: subject.into(),
            index,
        }
    }

    /// The subject that held the number when it was released.
    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// The pool-relative number that was released: a subnet pool's slot index, or an account
    /// pool's offset from its base uid.
    #[must_use]
    pub const fn index(&self) -> u32 {
        self.index
    }
}

impl fmt::Display for Burn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} released index {}", self.subject, self.index)
    }
}

/// A ledger as the caller persists it.
///
/// `allocations` maps a subject to the number it holds; `released` maps a released number to the
/// subject that held it; `next_index` is the counter, a hint rather than a truth. The crate returns
/// this type sorted - allocations by subject, released by number - so two ledgers that hold the
/// same rows render the same state. It also accepts it unsorted, because a caller reading rows from
/// anywhere will produce them in whatever order that anywhere has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LedgerState {
    /// Live allocations, as `(subject, number)` rows.
    pub allocations: Vec<(String, u32)>,
    /// Release records, as `(number, subject)` rows.
    pub released: Vec<(u32, String)>,
    /// The counter as a hint: the number the ledger would have issued next, at least.
    pub next_index: u64,
}

/// A state that has been read, sorted and found consistent.
pub(crate) struct Checked {
    pub(crate) allocations: BTreeMap<String, u32>,
    pub(crate) released: BTreeMap<u32, String>,
    pub(crate) next_index: u64,
}

/// Read a state, or refuse it.
///
/// `slots` is how many numbers the pool issues, and `pool` names the pool in the refusal. The
/// conditions are checked in the order [`crate::StateFault`] states them, and within one condition
/// the lowest number wins, with the subjects named in byte order. Nothing about the answer depends
/// on the order the rows arrived in.
///
/// # Errors
///
/// [`Refusal::StateFault`] for the first condition the state exhibits, in that stated order:
/// a live number the pool does not issue, one subject holding two numbers, two subjects on one
/// number, two releases of one number, or a number that is both live and released.
pub(crate) fn check(state: LedgerState, slots: u64, pool: &str) -> Result<Checked, Refusal> {
    let LedgerState {
        allocations,
        released,
        next_index,
    } = state;

    let fault = |fault: crate::StateFault| Refusal::StateFault {
        pool: pool.to_owned(),
        fault,
    };

    // Rows are a set: a number can be reached by one subject at a time, and a set of subjects per
    // number is what the conditions below are stated over. Iterating a `BTreeMap` visits numbers in
    // ascending order, and a `BTreeSet` visits subjects in byte order, so the selection inside each
    // condition is the stated one and not the arrival one. The maps borrow the rows, so they are
    // scoped: the rows cannot be moved into the result while a condition could still read them.
    {
        let mut holders: BTreeMap<u32, BTreeSet<&str>> = BTreeMap::new();
        let mut numbers_of: BTreeMap<&str, BTreeSet<u32>> = BTreeMap::new();
        for (subject, index) in &allocations {
            holders.entry(*index).or_default().insert(subject.as_str());
            numbers_of
                .entry(subject.as_str())
                .or_default()
                .insert(*index);
        }
        let mut releasers: BTreeMap<u32, BTreeSet<&str>> = BTreeMap::new();
        for (index, subject) in &released {
            releasers
                .entry(*index)
                .or_default()
                .insert(subject.as_str());
        }

        for (index, subjects) in &holders {
            if u64::from(*index) >= slots {
                let Some(subject) = subjects.iter().next() else {
                    continue;
                };
                return Err(fault(crate::StateFault::AllocationOutsidePool {
                    subject: (*subject).to_owned(),
                    slot: *index,
                }));
            }
        }

        for (subject, numbers) in &numbers_of {
            let mut two = numbers.iter();
            if let (Some(first), Some(second)) = (two.next(), two.next()) {
                return Err(fault(crate::StateFault::SubjectHeldTwice {
                    subject: (*subject).to_owned(),
                    first: *first,
                    second: *second,
                }));
            }
        }

        for (index, subjects) in &holders {
            let mut two = subjects.iter();
            if let (Some(first), Some(second)) = (two.next(), two.next()) {
                return Err(fault(crate::StateFault::SlotHeldTwice {
                    slot: *index,
                    first: (*first).to_owned(),
                    second: (*second).to_owned(),
                }));
            }
        }

        for (index, subjects) in &releasers {
            let mut two = subjects.iter();
            if let (Some(first), Some(second)) = (two.next(), two.next()) {
                return Err(fault(crate::StateFault::SlotReleasedTwice {
                    slot: *index,
                    first: (*first).to_owned(),
                    second: (*second).to_owned(),
                }));
            }
        }

        for (index, subjects) in &holders {
            if let (Some(subject), Some(released_by)) =
                (subjects.iter().next(), releasers.get(index))
            {
                let Some(released_by) = released_by.iter().next() else {
                    continue;
                };
                return Err(fault(crate::StateFault::SlotLiveAndReleased {
                    slot: *index,
                    subject: (*subject).to_owned(),
                    released_by: (*released_by).to_owned(),
                }));
            }
        }
    }

    Ok(Checked {
        allocations: allocations.into_iter().collect(),
        released: released.into_iter().collect(),
        next_index,
    })
}
