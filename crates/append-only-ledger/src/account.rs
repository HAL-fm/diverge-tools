//! The account ledger: one permanent uid/gid pair per subject, released means burned.
//!
//! A host account is identified by a number pair, and the pair is what every file, process and
//! socket on the host is stamped with. Reusing a released pair is the same failure as reusing a
//! released subnet: a later subject inherits everything the earlier one left owned by that number.
//! So the rules are the same rules, over a different pool:
//!
//! - [`UidLedger::allocate`] is idempotent and hands out `(base + index, base + index)`.
//! - [`UidLedger::release`] burns the offset: it is never issued again, and the counter is never
//!   decremented.
//! - [`UidLedger::verify`] compares a number a host reports against the record and refuses a
//!   disagreement; [`UidLedger::adopt`] records a number a host already uses, at that number.
//!
//! The gid equals the uid by construction. That is the reference's rule and it is kept: one number
//! pair per subject, derived from one allocation, so the two halves cannot drift apart.

use std::collections::BTreeMap;
use std::fmt;

use crate::refusal::Refusal;
use crate::state::{self, Burn, LedgerState};

/// A uid pool: a base and how many numbers above it are issued.
///
/// The last number issued is `base + slots - 1`, and the whole range has to fit a uid, so a pool
/// that would run past the top of the `u32` range is refused rather than wrapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UidPool {
    base_uid: u32,
    slots: u32,
}

impl UidPool {
    /// A pool of `slots` numbers starting at `base_uid`.
    ///
    /// # Errors
    ///
    /// [`Refusal::InvalidUidPool`] when the pool holds no slot at all, or when its last number does
    /// not fit the uid range.
    pub fn new(base_uid: u32, slots: u32) -> Result<Self, Refusal> {
        let last = u64::from(base_uid) + u64::from(slots);
        if slots == 0 {
            return Err(Refusal::InvalidUidPool {
                pool: format!("{base_uid}+{slots}"),
                problem: "a pool holds at least one slot",
            });
        }
        if last - 1 > u64::from(u32::MAX) {
            return Err(Refusal::InvalidUidPool {
                pool: format!("{base_uid}+{slots}"),
                problem: "the last uid of the pool is past the top of the uid range",
            });
        }
        Ok(Self { base_uid, slots })
    }

    /// The first number the pool issues.
    #[must_use]
    pub const fn base_uid(&self) -> u32 {
        self.base_uid
    }

    /// How many numbers the pool issues.
    #[must_use]
    pub const fn slots(&self) -> u32 {
        self.slots
    }

    /// The first number the pool issues, which is the base.
    #[must_use]
    pub const fn first_uid(&self) -> u32 {
        self.base_uid
    }

    /// The last number the pool issues.
    #[must_use]
    pub const fn last_uid(&self) -> u32 {
        self.base_uid + (self.slots - 1)
    }

    /// The uid at an offset in the pool.
    ///
    /// # Errors
    ///
    /// [`Refusal::AccountPoolExhausted`] when the offset is at or past [`UidPool::slots`], naming
    /// the pool and its size rather than wrapping the offset around.
    pub fn uid(&self, index: u32) -> Result<u32, Refusal> {
        if index >= self.slots {
            return Err(self.exhausted());
        }
        Ok(self.base_uid + index)
    }

    /// The offset of a uid in the pool, when the pool issues it.
    #[must_use]
    pub fn index_of(&self, uid: u32) -> Option<u32> {
        if uid < self.base_uid {
            return None;
        }
        let index = uid - self.base_uid;
        if index >= self.slots {
            return None;
        }
        Some(index)
    }

    /// The refusal for a pool with nothing left to issue.
    #[must_use]
    pub fn exhausted(&self) -> Refusal {
        Refusal::AccountPoolExhausted {
            pool: self.to_string(),
            slots: u64::from(self.slots),
        }
    }
}

impl fmt::Display for UidPool {
    /// `20000..=59999`, which is how a refusal names the pool.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..={}", self.first_uid(), self.last_uid())
    }
}

/// An account handed to a subject: its offset in the pool and the number pair it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Account {
    index: u32,
    uid: u32,
}

impl Account {
    /// The offset in the pool, which is the number the ledger stores.
    #[must_use]
    pub const fn index(&self) -> u32 {
        self.index
    }

    /// The uid.
    #[must_use]
    pub const fn uid(&self) -> u32 {
        self.uid
    }

    /// The gid, which is the uid.
    #[must_use]
    pub const fn gid(&self) -> u32 {
        self.uid
    }
}

impl fmt::Display for Account {
    /// `20000/20000`, uid then gid.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.uid, self.gid())
    }
}

/// An append-only allocator for one uid pool.
#[derive(Debug, Clone)]
pub struct UidLedger {
    pool: UidPool,
    allocations: BTreeMap<String, u32>,
    released: BTreeMap<u32, String>,
    next_index: u64,
}

impl UidLedger {
    /// An empty ledger over a pool.
    #[must_use]
    pub fn new(pool: UidPool) -> Self {
        Self {
            pool,
            allocations: BTreeMap::new(),
            released: BTreeMap::new(),
            next_index: 0,
        }
    }

    /// A ledger rebuilt from the state a caller persisted.
    ///
    /// The rows are pool offsets, exactly as a subnet ledger's rows are slots; a caller that
    /// persisted uids converts them with [`UidPool::index_of`] as it writes and [`UidPool::uid`] as
    /// it reads.
    ///
    /// # Errors
    ///
    /// [`Refusal::StateFault`] for a state that contradicts itself, selected by the order
    /// [`crate::StateFault`] states rather than by the order the rows arrived in.
    pub fn from_state(pool: UidPool, state: LedgerState) -> Result<Self, Refusal> {
        let checked = state::check(state, u64::from(pool.slots()), &pool.to_string())?;
        Ok(Self {
            pool,
            allocations: checked.allocations,
            released: checked.released,
            next_index: checked.next_index,
        })
    }

    /// The pool this ledger allocates from.
    #[must_use]
    pub const fn pool(&self) -> &UidPool {
        &self.pool
    }

    /// How many numbers the pool issues.
    #[must_use]
    pub const fn slots(&self) -> u32 {
        self.pool.slots()
    }

    /// The counter: the offset the ledger would issue next, at least.
    ///
    /// A hint rather than a truth, for the same reason as the subnet ledger's counter: it never
    /// decreases, and allocation lifts it past every offset the ledger knows about.
    #[must_use]
    pub const fn next_index(&self) -> u64 {
        self.next_index
    }

    /// The account a subject holds, or the next free one, which is then recorded against it.
    ///
    /// # Errors
    ///
    /// [`Refusal::AccountPoolExhausted`] when every number has been issued or released, naming the
    /// pool and its size.
    pub fn allocate(&mut self, subject: &str) -> Result<Account, Refusal> {
        if let Some(index) = self.allocations.get(subject).copied() {
            return Ok(Account {
                index,
                uid: self.pool.uid(index)?,
            });
        }
        let index = self.next_free()?;
        let uid = self.pool.uid(index)?;
        self.allocations.insert(subject.to_owned(), index);
        self.next_index = u64::from(index) + 1;
        Ok(Account { index, uid })
    }

    /// The account a subject holds. Never allocates.
    #[must_use]
    pub fn account(&self, subject: &str) -> Option<Account> {
        let index = *self.allocations.get(subject)?;
        let uid = self.pool.uid(index).ok()?;
        Some(Account { index, uid })
    }

    /// The uid a subject holds. Never allocates.
    #[must_use]
    pub fn uid_of(&self, subject: &str) -> Option<u32> {
        self.account(subject).map(|account| account.uid())
    }

    /// The gid a subject holds, which is its uid. Never allocates.
    #[must_use]
    pub fn gid_of(&self, subject: &str) -> Option<u32> {
        self.uid_of(subject)
    }

    /// Forget a subject's account and record that the number was released.
    ///
    /// Returns the release record, or `None` when the subject held nothing.
    pub fn release(&mut self, subject: &str) -> Option<Burn> {
        let index = self.allocations.remove(subject)?;
        self.released.insert(index, subject.to_owned());
        Some(Burn::new(subject, index))
    }

    /// Compare a uid a host reports against the one the ledger records.
    ///
    /// `None` means nothing was reported and the recorded uid is returned as it stands. An
    /// unreported number is the absence of a report, not the number zero: a host that reports zero
    /// is reporting a mismatch, and is refused as one.
    ///
    /// # Errors
    ///
    /// [`Refusal::NoAllocation`] when the subject holds nothing, and [`Refusal::AccountConflict`]
    /// when the reported uid disagrees with the record.
    pub fn verify(&self, subject: &str, observed: Option<u32>) -> Result<u32, Refusal> {
        let Some(index) = self.allocations.get(subject).copied() else {
            return Err(Refusal::NoAllocation {
                subject: subject.to_owned(),
            });
        };
        let recorded = self.pool.uid(index)?;
        match observed {
            None => Ok(recorded),
            Some(reported) if reported == recorded => Ok(recorded),
            Some(reported) => Err(Refusal::AccountConflict {
                subject: subject.to_owned(),
                recorded,
                observed: reported,
            }),
        }
    }

    /// Record the uid a host already issues to the subject, keeping that number.
    ///
    /// # Errors
    ///
    /// Checked in this order, and the first failing condition is the refusal:
    ///
    /// 1. [`Refusal::ObservedNotInPool`] - the reported uid is not one this pool issues.
    /// 2. [`Refusal::AccountConflict`] - the subject already holds a different uid.
    /// 3. [`Refusal::UidBurned`] - the uid was released and is never issued again.
    /// 4. [`Refusal::UidTaken`] - another subject holds the uid.
    pub fn adopt(&mut self, subject: &str, observed: u32) -> Result<Account, Refusal> {
        let Some(index) = self.pool.index_of(observed) else {
            return Err(Refusal::ObservedNotInPool {
                subject: subject.to_owned(),
                observed: observed.to_string(),
                pool: self.pool.to_string(),
            });
        };
        if let Some(held) = self.allocations.get(subject).copied() {
            let recorded = self.pool.uid(held)?;
            if recorded == observed {
                return Ok(Account {
                    index: held,
                    uid: recorded,
                });
            }
            return Err(Refusal::AccountConflict {
                subject: subject.to_owned(),
                recorded,
                observed,
            });
        }
        if let Some(released_by) = self.released.get(&index) {
            return Err(Refusal::UidBurned {
                subject: subject.to_owned(),
                uid: observed,
                released_by: released_by.clone(),
            });
        }
        if let Some((holder, _)) = self.allocations.iter().find(|(_, held)| **held == index) {
            return Err(Refusal::UidTaken {
                subject: subject.to_owned(),
                uid: observed,
                holder: holder.clone(),
            });
        }
        self.allocations.insert(subject.to_owned(), index);
        self.next_index = self.next_index.max(u64::from(index) + 1);
        Ok(Account {
            index,
            uid: observed,
        })
    }

    /// Whether a uid was released.
    #[must_use]
    pub fn is_released(&self, uid: u32) -> bool {
        match self.pool.index_of(uid) {
            Some(index) => self.released.contains_key(&index),
            None => false,
        }
    }

    /// The subject that held a uid when it was released.
    #[must_use]
    pub fn released_by(&self, uid: u32) -> Option<&str> {
        let index = self.pool.index_of(uid)?;
        self.released.get(&index).map(String::as_str)
    }

    /// Every live allocation, in subject order, with the uid it holds.
    pub fn allocations(&self) -> impl Iterator<Item = (&str, u32)> {
        self.allocations.iter().filter_map(|(subject, index)| {
            let uid = self.pool.uid(*index).ok()?;
            Some((subject.as_str(), uid))
        })
    }

    /// Every release record, in offset order, with the uid it names.
    pub fn releases(&self) -> impl Iterator<Item = (Burn, u32)> {
        self.released.iter().filter_map(|(index, subject)| {
            let uid = self.pool.uid(*index).ok()?;
            Some((Burn::new(subject.clone(), *index), uid))
        })
    }

    /// The state a caller persists: allocations in subject order, releases in offset order.
    #[must_use]
    pub fn state(&self) -> LedgerState {
        LedgerState {
            allocations: self
                .allocations
                .iter()
                .map(|(subject, index)| (subject.clone(), *index))
                .collect(),
            released: self
                .released
                .iter()
                .map(|(index, subject)| (*index, subject.clone()))
                .collect(),
            next_index: self.next_index,
        }
    }

    /// The lowest offset that might be free.
    fn high_water(&self) -> u64 {
        self.allocations
            .values()
            .map(|index| u64::from(*index) + 1)
            .chain(self.released.keys().map(|index| u64::from(*index) + 1))
            .chain(std::iter::once(self.next_index))
            .max()
            .unwrap_or(self.next_index)
    }

    /// The next offset that is neither live nor released.
    fn next_free(&self) -> Result<u32, Refusal> {
        let slots = u64::from(self.pool.slots());
        let mut candidate = self.high_water();
        while candidate < slots {
            if let Ok(index) = u32::try_from(candidate)
                && !self.held(index)
                && !self.released.contains_key(&index)
            {
                return Ok(index);
            }
            candidate += 1;
        }
        Err(self.pool.exhausted())
    }

    /// Whether any subject holds the offset.
    fn held(&self, index: u32) -> bool {
        self.allocations.values().any(|held| *held == index)
    }
}

impl fmt::Display for UidLedger {
    /// The pool, the live rows, the release records and the counter, in that order.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}; live [", self.pool)?;
        for (position, (subject, index)) in self.allocations.iter().enumerate() {
            if position > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{subject}={index}")?;
        }
        f.write_str("]; released [")?;
        for (position, (index, subject)) in self.released.iter().enumerate() {
            if position > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{index}={subject}")?;
        }
        write!(f, "]; next {}", self.next_index)
    }
}
