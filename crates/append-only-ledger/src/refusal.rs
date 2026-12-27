//! The typed refusals, each with a stable code.
//!
//! A refusal is what this crate returns instead of a repaired answer, a default, or a panic. The
//! code is the part a caller routes on, so a code is added and never renamed; the rendered text is
//! for the person reading the log line, and quotes the values it is about.

use std::fmt;

/// Why a ledger operation was refused.
///
/// A refusal means nothing was written: an allocation that could not be made did not consume a
/// slot, an adoption that could not be accepted did not record a number, and a state that could not
/// be read became no ledger at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A block's text was not an IPv4 block this crate can read.
    InvalidCidr {
        /// The text as it arrived, untrimmed.
        text: String,
        /// The first thing wrong with it.
        problem: &'static str,
    },
    /// A pool could not be built from its block and slot prefix length.
    InvalidPool {
        /// The block's text as it arrived, or the rendered block when the slot prefix is at fault.
        pool: String,
        /// The first thing wrong with it.
        problem: &'static str,
    },
    /// A uid pool could not be built from its base and slot count.
    InvalidUidPool {
        /// The pool as it was declared, `base..=last` or `base+count`.
        pool: String,
        /// The first thing wrong with it.
        problem: &'static str,
    },
    /// A supplied ledger state contradicted itself.
    StateFault {
        /// The pool the state was offered for.
        pool: String,
        /// The fault, chosen by the stated order rather than by the order rows arrived in.
        fault: StateFault,
    },
    /// Every slot of a subnet pool has been issued or released.
    PoolExhausted {
        /// The pool's block, in canonical form.
        pool: String,
        /// The prefix length of one slot.
        slot_prefix_len: u8,
        /// How many slots the pool holds.
        slots: u64,
    },
    /// Every slot of a uid pool has been issued or released.
    AccountPoolExhausted {
        /// The pool as the crate renders it, `base..=last`.
        pool: String,
        /// How many slots the pool holds.
        slots: u64,
    },
    /// The ledger records no allocation for the subject.
    NoAllocation {
        /// The subject that was asked about.
        subject: String,
    },
    /// A recorded subnet and a reported one disagree.
    SubnetConflict {
        /// The subject the disagreement is about.
        subject: String,
        /// The block the ledger records.
        recorded: String,
        /// The block that was reported.
        observed: String,
        /// The first thing wrong with the reported block, when it could not be read at all.
        problem: Option<&'static str>,
    },
    /// A recorded uid and a reported one disagree.
    AccountConflict {
        /// The subject the disagreement is about.
        subject: String,
        /// The uid the ledger records.
        recorded: u32,
        /// The uid that was reported.
        observed: u32,
    },
    /// A reported number is not a slot of the pool it is offered to.
    ObservedNotInPool {
        /// The subject the number is offered for.
        subject: String,
        /// The number the caller reports.
        observed: String,
        /// The pool that does not issue it.
        pool: String,
    },
    /// The reported slot was released and may never be issued again.
    SlotBurned {
        /// The subject whose adoption was refused.
        subject: String,
        /// The slot that was released.
        slot: u32,
        /// The subject that held it when it was released.
        released_by: String,
    },
    /// The reported slot is held by another subject.
    SlotTaken {
        /// The subject whose adoption was refused.
        subject: String,
        /// The slot that is already held.
        slot: u32,
        /// The subject holding it.
        holder: String,
    },
    /// The reported uid was released and may never be issued again.
    UidBurned {
        /// The subject whose adoption was refused.
        subject: String,
        /// The uid that was released.
        uid: u32,
        /// The subject that held it when it was released.
        released_by: String,
    },
    /// The reported uid is held by another subject.
    UidTaken {
        /// The subject whose adoption was refused.
        subject: String,
        /// The uid that is already held.
        uid: u32,
        /// The subject holding it.
        holder: String,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version; a new refusal gets a new code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidCidr { .. } => "invalid_cidr",
            Self::InvalidPool { .. } => "invalid_pool",
            Self::InvalidUidPool { .. } => "invalid_uid_pool",
            Self::StateFault { fault, .. } => fault.code(),
            Self::PoolExhausted { .. } => "pool_exhausted",
            Self::AccountPoolExhausted { .. } => "account_pool_exhausted",
            Self::NoAllocation { .. } => "no_allocation",
            Self::SubnetConflict { .. } => "subnet_conflict",
            Self::AccountConflict { .. } => "account_conflict",
            Self::ObservedNotInPool { .. } => "observed_not_in_pool",
            Self::SlotBurned { .. } => "slot_burned",
            Self::SlotTaken { .. } => "slot_taken",
            Self::UidBurned { .. } => "uid_burned",
            Self::UidTaken { .. } => "uid_taken",
        }
    }

    /// The subject this refusal is about, when it is about one.
    #[must_use]
    pub fn subject(&self) -> Option<&str> {
        match self {
            Self::NoAllocation { subject }
            | Self::SubnetConflict { subject, .. }
            | Self::AccountConflict { subject, .. }
            | Self::ObservedNotInPool { subject, .. }
            | Self::SlotBurned { subject, .. }
            | Self::SlotTaken { subject, .. }
            | Self::UidBurned { subject, .. }
            | Self::UidTaken { subject, .. } => Some(subject),
            _ => None,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCidr { text, problem } => {
                write!(f, "the block {text:?} was refused: {problem}")
            }
            Self::InvalidPool { pool, problem } => {
                write!(f, "the subnet pool {pool:?} was refused: {problem}")
            }
            Self::InvalidUidPool { pool, problem } => {
                write!(f, "the uid pool {pool} was refused: {problem}")
            }
            Self::StateFault { pool, fault } => {
                write!(f, "the ledger state for pool {pool} was refused: {fault}")
            }
            Self::PoolExhausted {
                pool,
                slot_prefix_len,
                slots,
            } => write!(
                f,
                "subnet pool {pool} holds {slots} slots of /{slot_prefix_len} and every one of \
                 them has been issued or released; a released slot is never issued again"
            ),
            Self::AccountPoolExhausted { pool, slots } => write!(
                f,
                "uid pool {pool} holds {slots} slots and every one of them has been issued or \
                 released; a released uid is never issued again"
            ),
            Self::NoAllocation { subject } => {
                write!(f, "no allocation is recorded for subject {subject:?}")
            }
            Self::SubnetConflict {
                subject,
                recorded,
                observed,
                problem,
            } => {
                write!(
                    f,
                    "subject {subject:?}: the ledger records {recorded} but the report says \
                     {observed}"
                )?;
                match problem {
                    Some(problem) => write!(
                        f,
                        ", which cannot be compared at all: {problem}; refusing to renumber"
                    ),
                    None => write!(
                        f,
                        "; the ledger is authoritative and refuses to renumber a live network"
                    ),
                }
            }
            Self::AccountConflict {
                subject,
                recorded,
                observed,
            } => write!(
                f,
                "subject {subject:?}: the ledger records uid {recorded} but the host reports \
                 {observed}; refusing to renumber a host account"
            ),
            Self::ObservedNotInPool {
                subject,
                observed,
                pool,
            } => write!(
                f,
                "subject {subject:?}: the reported number {observed} is not a slot of pool {pool}"
            ),
            Self::SlotBurned {
                subject,
                slot,
                released_by,
            } => write!(
                f,
                "subject {subject:?}: slot {slot} was released by {released_by:?} and is never \
                 issued again, not even by adoption"
            ),
            Self::SlotTaken {
                subject,
                slot,
                holder,
            } => write!(
                f,
                "subject {subject:?}: slot {slot} is already held by {holder:?}"
            ),
            Self::UidBurned {
                subject,
                uid,
                released_by,
            } => write!(
                f,
                "subject {subject:?}: uid {uid} was released by {released_by:?} and is never \
                 issued again, not even by adoption"
            ),
            Self::UidTaken {
                subject,
                uid,
                holder,
            } => write!(
                f,
                "subject {subject:?}: uid {uid} is already held by {holder:?}"
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// The way a supplied ledger state contradicted itself.
///
/// The order of these variants is the order a state is read in, which is what makes the refusal for
/// a state with several faults a function of the state rather than of the row order: the first
/// variant below that the state exhibits is the one reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateFault {
    /// A live allocation names a number the pool does not issue.
    AllocationOutsidePool {
        /// The subject holding it.
        subject: String,
        /// The number it holds.
        slot: u32,
    },
    /// One subject holds two numbers.
    SubjectHeldTwice {
        /// The subject.
        subject: String,
        /// The lower of the two numbers.
        first: u32,
        /// The next one.
        second: u32,
    },
    /// Two subjects hold one number.
    SlotHeldTwice {
        /// The number they share.
        slot: u32,
        /// The lower of the two subjects in byte order.
        first: String,
        /// The next one.
        second: String,
    },
    /// Two subjects released one number.
    SlotReleasedTwice {
        /// The number they released.
        slot: u32,
        /// The lower of the two subjects in byte order.
        first: String,
        /// The next one.
        second: String,
    },
    /// A number is both live and released.
    SlotLiveAndReleased {
        /// The number.
        slot: u32,
        /// The subject holding it.
        subject: String,
        /// The subject whose release is recorded for it.
        released_by: String,
    },
}

impl StateFault {
    /// A stable code for this fault.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::AllocationOutsidePool { .. } => "allocation_outside_pool",
            Self::SubjectHeldTwice { .. } => "subject_held_twice",
            Self::SlotHeldTwice { .. } => "slot_held_twice",
            Self::SlotReleasedTwice { .. } => "slot_released_twice",
            Self::SlotLiveAndReleased { .. } => "slot_live_and_released",
        }
    }
}

impl fmt::Display for StateFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AllocationOutsidePool { subject, slot } => write!(
                f,
                "{subject:?} holds {slot}, which is not a number this pool issues"
            ),
            Self::SubjectHeldTwice {
                subject,
                first,
                second,
            } => write!(
                f,
                "{subject:?} holds both {first} and {second}, and a subject holds one number"
            ),
            Self::SlotHeldTwice {
                slot,
                first,
                second,
            } => write!(f, "{slot} is held by both {first:?} and {second:?}"),
            Self::SlotReleasedTwice {
                slot,
                first,
                second,
            } => write!(
                f,
                "{slot} is recorded as released by both {first:?} and {second:?}"
            ),
            Self::SlotLiveAndReleased {
                slot,
                subject,
                released_by,
            } => write!(
                f,
                "{slot} is held by {subject:?} and also recorded as released by {released_by:?}"
            ),
        }
    }
}
