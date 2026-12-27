//! The subnet ledger: one permanent slot per subject, and a released slot burned for good.
//!
//! See the crate root for the rule this type exists for. The mechanics worth knowing here are:
//!
//! - [`SubnetLedger::allocate`] is idempotent: a subject that holds a slot gets that slot back and
//!   no second slot is consumed.
//! - [`SubnetLedger::release`] removes the live row and records the release against the slot. The
//!   counter is untouched, and the slot stays in the release map, so the next allocation cannot
//!   reach it: [`SubnetLedger::allocate`] starts at the highest number the ledger knows about and
//!   skips both live and released ones while walking up.
//! - [`SubnetLedger::adopt`] records a number an existing deployment already uses, whatever the
//!   ledger would have chosen next, and [`SubnetLedger::verify`] compares a reported block against
//!   the recorded one without changing anything.
//!
//! ```text
//! let mut ledger = SubnetLedger::new(pool);
//! let first = ledger.allocate("alpha")?;    // slot 0
//! ledger.release("alpha");                  // slot 0 is burned, not freed
//! let next = ledger.allocate("beta")?;      // slot 1, never slot 0
//! ```

use std::collections::BTreeMap;
use std::fmt;

use crate::cidr::Cidr;
use crate::pool::Pool;
use crate::refusal::Refusal;
use crate::state::{self, Burn, LedgerState};

/// A slot handed to a subject: its index and the block that index names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    index: u32,
    cidr: Cidr,
}

impl Slot {
    /// The index, which is the number the ledger stores.
    #[must_use]
    pub const fn index(&self) -> u32 {
        self.index
    }

    /// The block the index names.
    #[must_use]
    pub const fn cidr(&self) -> Cidr {
        self.cidr
    }
}

impl fmt::Display for Slot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.cidr, f)
    }
}

/// An append-only allocator for one subnet pool.
#[derive(Debug, Clone)]
pub struct SubnetLedger {
    pool: Pool,
    allocations: BTreeMap<String, u32>,
    released: BTreeMap<u32, String>,
    next_index: u64,
}

impl SubnetLedger {
    /// An empty ledger over a pool.
    #[must_use]
    pub fn new(pool: Pool) -> Self {
        Self {
            pool,
            allocations: BTreeMap::new(),
            released: BTreeMap::new(),
            next_index: 0,
        }
    }

    /// A ledger rebuilt from the state a caller persisted.
    ///
    /// Rows may arrive in any order; they are sorted before anything is read, so two calls with the
    /// same rows answer the same way.
    ///
    /// # Errors
    ///
    /// [`Refusal::StateFault`] for a state that contradicts itself, selected by the order
    /// [`crate::StateFault`] states rather than by the order the rows arrived in.
    pub fn from_state(pool: Pool, state: LedgerState) -> Result<Self, Refusal> {
        let checked = state::check(state, pool.slots(), &pool.to_string())?;
        Ok(Self {
            pool,
            allocations: checked.allocations,
            released: checked.released,
            next_index: checked.next_index,
        })
    }

    /// The pool this ledger allocates from.
    #[must_use]
    pub const fn pool(&self) -> &Pool {
        &self.pool
    }

    /// How many slots the pool holds.
    #[must_use]
    pub const fn slots(&self) -> u64 {
        self.pool.slots()
    }

    /// The counter: the number the ledger would issue next, at least.
    ///
    /// A hint rather than a truth. It never decreases - not on a release, not on an adoption that
    /// lands below it - and allocation lifts it past every number the ledger already knows about, so
    /// a state whose counter sits too low cannot reissue anything.
    #[must_use]
    pub const fn next_index(&self) -> u64 {
        self.next_index
    }

    /// The slot a subject holds, or the next free one, which is then recorded against it.
    ///
    /// # Errors
    ///
    /// [`Refusal::PoolExhausted`] when every slot has been issued or released, naming the pool and
    /// its size. An index past the last slot is never returned.
    pub fn allocate(&mut self, subject: &str) -> Result<Slot, Refusal> {
        if let Some(index) = self.allocations.get(subject).copied() {
            return Ok(Slot {
                index,
                cidr: self.pool.slot(u64::from(index))?,
            });
        }
        let index = self.next_free()?;
        let cidr = self.pool.slot(u64::from(index))?;
        self.allocations.insert(subject.to_owned(), index);
        self.next_index = u64::from(index) + 1;
        Ok(Slot { index, cidr })
    }

    /// The slot a subject holds. Never allocates.
    #[must_use]
    pub fn allocation(&self, subject: &str) -> Option<Slot> {
        let index = *self.allocations.get(subject)?;
        let cidr = self.pool.slot(u64::from(index)).ok()?;
        Some(Slot { index, cidr })
    }

    /// The block a subject holds. Never allocates.
    #[must_use]
    pub fn cidr(&self, subject: &str) -> Option<Cidr> {
        self.allocation(subject).map(|slot| slot.cidr())
    }

    /// Forget a subject's slot and record that the slot was released. It is never issued again.
    ///
    /// Returns the release record, or `None` when the subject held nothing: releasing a subject the
    /// ledger never allocated burns nothing, because no number was ever attached to it.
    pub fn release(&mut self, subject: &str) -> Option<Burn> {
        let index = self.allocations.remove(subject)?;
        self.released.insert(index, subject.to_owned());
        Some(Burn::new(subject, index))
    }

    /// Compare a reported block against the one the ledger records for the subject.
    ///
    /// An observation of `None`, or of an empty text, means nothing was reported and the recorded
    /// block is returned as it stands. Nothing is changed by this call: a disagreement is a refusal,
    /// never a repair.
    ///
    /// # Errors
    ///
    /// [`Refusal::NoAllocation`] when the subject holds nothing, and [`Refusal::SubnetConflict`]
    /// when the reported block disagrees with the record or cannot be read at all.
    pub fn verify(&self, subject: &str, observed: Option<&str>) -> Result<Cidr, Refusal> {
        let Some(index) = self.allocations.get(subject).copied() else {
            return Err(Refusal::NoAllocation {
                subject: subject.to_owned(),
            });
        };
        let recorded = self.pool.slot(u64::from(index))?;
        let Some(text) = observed.filter(|text| !text.is_empty()) else {
            return Ok(recorded);
        };
        match Cidr::parse(text) {
            Ok(block) if block == recorded => Ok(recorded),
            Ok(block) => Err(Refusal::SubnetConflict {
                subject: subject.to_owned(),
                recorded: recorded.to_string(),
                observed: block.to_string(),
                problem: None,
            }),
            Err(error) => Err(Refusal::SubnetConflict {
                subject: subject.to_owned(),
                recorded: recorded.to_string(),
                observed: text.to_owned(),
                problem: match &error {
                    Refusal::InvalidCidr { problem, .. } => Some(*problem),
                    _ => None,
                },
            }),
        }
    }

    /// Record the block a subject already uses, keeping its own number.
    ///
    /// An adopted allocation keeps the number it has, even when that is not the number the ledger
    /// would have chosen next, because a live network is not renumbered to tidy a counter. The
    /// counter is lifted to one past the adopted number, so the next allocation still hands out a
    /// number nobody holds.
    ///
    /// # Errors
    ///
    /// Checked in this order, and the first failing condition is the refusal:
    ///
    /// 1. [`Refusal::InvalidCidr`] - the reported text is not a block this crate can read.
    /// 2. [`Refusal::ObservedNotInPool`] - the block is not one of this pool's slots.
    /// 3. [`Refusal::SubnetConflict`] - the subject already holds a different block.
    /// 4. [`Refusal::SlotBurned`] - the slot was released and is never issued again.
    /// 5. [`Refusal::SlotTaken`] - another subject holds the slot.
    ///
    /// The order is a property of the set of conditions, not of the order they are met in: an input
    /// that fails several of them answers the same refusal every time.
    pub fn adopt(&mut self, subject: &str, observed: &str) -> Result<Slot, Refusal> {
        let block = Cidr::parse(observed)?;
        let Some(index) = self.pool.slot_of(block) else {
            return Err(Refusal::ObservedNotInPool {
                subject: subject.to_owned(),
                observed: block.to_string(),
                pool: self.pool.block().to_string(),
            });
        };
        if let Some(held) = self.allocations.get(subject).copied() {
            let recorded = self.pool.slot(u64::from(held))?;
            if recorded == block {
                return Ok(Slot {
                    index: held,
                    cidr: recorded,
                });
            }
            return Err(Refusal::SubnetConflict {
                subject: subject.to_owned(),
                recorded: recorded.to_string(),
                observed: block.to_string(),
                problem: None,
            });
        }
        if let Some(released_by) = self.released.get(&index) {
            return Err(Refusal::SlotBurned {
                subject: subject.to_owned(),
                slot: index,
                released_by: released_by.clone(),
            });
        }
        if let Some((holder, _)) = self.allocations.iter().find(|(_, held)| **held == index) {
            return Err(Refusal::SlotTaken {
                subject: subject.to_owned(),
                slot: index,
                holder: holder.clone(),
            });
        }
        self.allocations.insert(subject.to_owned(), index);
        self.next_index = self.next_index.max(u64::from(index) + 1);
        Ok(Slot { index, cidr: block })
    }

    /// Whether a slot was released.
    #[must_use]
    pub fn is_released(&self, slot: u32) -> bool {
        self.released.contains_key(&slot)
    }

    /// The subject that held a slot when it was released.
    #[must_use]
    pub fn released_by(&self, slot: u32) -> Option<&str> {
        self.released.get(&slot).map(String::as_str)
    }

    /// Every live allocation, in subject order.
    pub fn allocations(&self) -> impl Iterator<Item = (&str, u32)> {
        self.allocations
            .iter()
            .map(|(subject, index)| (subject.as_str(), *index))
    }

    /// Every release record, in slot order.
    pub fn releases(&self) -> impl Iterator<Item = Burn> {
        self.released
            .iter()
            .map(|(index, subject)| Burn::new(subject.clone(), *index))
    }

    /// The state a caller persists: allocations in subject order, releases in slot order.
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

    /// The lowest number that might be free.
    fn high_water(&self) -> u64 {
        self.allocations
            .values()
            .map(|index| u64::from(*index) + 1)
            .chain(self.released.keys().map(|index| u64::from(*index) + 1))
            .chain(std::iter::once(self.next_index))
            .max()
            .unwrap_or(self.next_index)
    }

    /// The next number that is neither live nor released.
    fn next_free(&self) -> Result<u32, Refusal> {
        let slots = self.pool.slots();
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

    /// Whether any subject holds the number.
    fn held(&self, index: u32) -> bool {
        self.allocations.values().any(|held| *held == index)
    }
}

impl fmt::Display for SubnetLedger {
    /// The pool, the live rows, the release records and the counter, in that order.
    ///
    /// Every list is in the order the ledger computed - subjects by byte order, slots ascending -
    /// so the same state renders the same line.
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
