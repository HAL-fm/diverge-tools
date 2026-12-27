//! Append-only permanent allocation of per-tenant subnets and uid/gid pairs.
//!
//! A tenant gets one IPv4 block and one host account, and keeps both for as long as the deployment
//! exists. This crate decides which block and which number, once, and never hands either to anyone
//! else. It holds no store, no clock and no socket: the state arrives as data from the caller and
//! leaves as a value the caller persists.
//!
//! ```
//! use append_only_ledger::{Pool, SubnetLedger};
//!
//! # fn main() -> Result<(), append_only_ledger::Refusal> {
//! let pool = Pool::parse("10.200.0.0/16", 24)?;      // 256 slots of /24
//! let mut ledger = SubnetLedger::new(pool);
//!
//! let first = ledger.allocate("alpha")?;              // slot 0, 10.200.0.0/24
//! assert_eq!(first.index(), 0);
//! assert_eq!(ledger.allocate("alpha")?, first);       // idempotent: same slot, no second one
//!
//! let burn = ledger.release("alpha").expect("a release record");
//! assert_eq!(burn.index(), 0);                        // slot 0 is burned, not freed
//! assert_eq!(ledger.allocate("beta")?.index(), 1);    // never slot 0 again
//! # Ok(())
//! # }
//! ```
//!
//! # The rule that matters: a released slot is burned
//!
//! Deleting a tenant does not return its block or its number to the pool. Reclaiming one means a
//! later tenant can be handed a block or a uid that a deleted tenant's peers, routes, files and
//! processes are still configured with, and that is a routing or ownership incident nobody notices
//! for a week. So a release **burns** the number, and burning is represented twice over, because
//! one representation is not enough to be sure:
//!
//! 1. **A release record.** [`SubnetLedger::release`] and [`UidLedger::release`] remove the live
//!    row and record the number against the subject that held it. The record is part of the state
//!    and survives every round trip, so a ledger can always answer "was this number ever used?".
//! 2. **A counter that never goes backwards.** Allocation starts at the highest number the ledger
//!    knows about - the counter, one past every live number, one past every released number - and
//!    walks up, skipping anything live or released. A release never touches the counter.
//!
//! Allocation consults **both**: it skips a number that is live or released regardless of what the
//! counter says, and it never starts below the counter. A state carrying a counter that sits too
//! low - merged from two stores, imported from a hand-edited file, restored from a backup taken
//! before the release - therefore cannot resurrect a burned number. `tests/allocation.rs` drives
//! release/allocate cycles and a stale-counter state; the vectors pin the reference's sequence
//! beside the port's.
//!
//! # Idempotency
//!
//! Allocating twice for one subject returns the same number and consumes no second slot. The
//! comparison is on the subject's recorded row, not on a caller-supplied token, so a retried
//! provision, a re-run after a partial failure, and a second process reading the same state all
//! settle on the number that already exists.
//!
//! # Adoption verifies, never renumbers
//!
//! An existing deployment is adopted by reporting what is already there:
//!
//! - [`SubnetLedger::verify`] and [`UidLedger::verify`] compare a reported value against the record
//!   and return the record on agreement. A disagreement is [`Refusal::SubnetConflict`] or
//!   [`Refusal::AccountConflict`] - a typed refusal, never a silent repair, because a renumber that
//!   quietly succeeds is invisible until something routes wrongly.
//! - [`SubnetLedger::adopt`] and [`UidLedger::adopt`] record a number for a subject the ledger does
//!   not know. **The adopted number is the reported one**, even when it is not the number the ledger
//!   would have chosen next, because a live network or host account is not renumbered to tidy a
//!   counter. The counter is then lifted past the adopted number, so the next allocation still hands
//!   out a number nobody holds.
//!
//! # Every refusal, and its code
//!
//! | code | variant | when |
//! |---|---|---|
//! | `invalid_cidr` | [`Refusal::InvalidCidr`] | a block's text is not a readable IPv4 block |
//! | `invalid_pool` | [`Refusal::InvalidPool`] | a slot prefix is over 32, or wider than the pool's own block |
//! | `invalid_uid_pool` | [`Refusal::InvalidUidPool`] | a uid pool holds no slot, or runs past the top of the uid range |
//! | `allocation_outside_pool` | [`StateFault::AllocationOutsidePool`] | a supplied state holds a number the pool does not issue |
//! | `subject_held_twice` | [`StateFault::SubjectHeldTwice`] | a supplied state gives one subject two numbers |
//! | `slot_held_twice` | [`StateFault::SlotHeldTwice`] | a supplied state gives one number two subjects |
//! | `slot_released_twice` | [`StateFault::SlotReleasedTwice`] | a supplied state releases one number twice |
//! | `slot_live_and_released` | [`StateFault::SlotLiveAndReleased`] | a supplied state holds and releases one number |
//! | `pool_exhausted` | [`Refusal::PoolExhausted`] | every subnet slot has been issued or released |
//! | `account_pool_exhausted` | [`Refusal::AccountPoolExhausted`] | every uid has been issued or released |
//! | `no_allocation` | [`Refusal::NoAllocation`] | the subject holds nothing, so there is nothing to compare |
//! | `subnet_conflict` | [`Refusal::SubnetConflict`] | the recorded block and the reported one disagree, or the report cannot be read |
//! | `account_conflict` | [`Refusal::AccountConflict`] | the recorded uid and the reported one disagree |
//! | `observed_not_in_pool` | [`Refusal::ObservedNotInPool`] | the reported number is not one this pool issues |
//! | `slot_burned` | [`Refusal::SlotBurned`] | the reported slot was released and may never be reissued |
//! | `slot_taken` | [`Refusal::SlotTaken`] | the reported slot is held by another subject |
//! | `uid_burned` | [`Refusal::UidBurned`] | the reported uid was released and may never be reissued |
//! | `uid_taken` | [`Refusal::UidTaken`] | the reported uid is held by another subject |
//!
//! A refusal means nothing was written. An allocation that refused consumed no slot, an adoption
//! that refused recorded no number, and a state that refused became no ledger at all.
//!
//! # The fixed refusal order
//!
//! When several conditions fail at once, the refusal is chosen by a **stated order over the set of
//! conditions**, not by whichever one a walk met first. There are three such orders:
//!
//! 1. **A supplied state**, by [`StateFault`]'s variant order: a live number outside the pool, then
//!    one subject holding two numbers, then two subjects on one number, then two releases of one
//!    number, then a number both live and released. Within a condition the lowest number is named,
//!    and the subjects are named in byte order.
//! 2. **A subnet adoption**: unreadable block, then a block that is not a slot of this pool, then a
//!    recorded block that disagrees, then a burned slot, then a slot held by another subject.
//! 3. **An account adoption**: a uid outside the pool, then a recorded uid that disagrees, then a
//!    burned uid, then a uid held by another subject.
//!
//! `tests/determinism.rs` proves each order rather than asserting it: it permutes a state with
//! several faults through every arrangement of its rows, and checks the refusal is identical in
//! every one - by code, by variant and by rendered text - and that an input failing two conditions
//! answers the earlier one whichever way it is spelled.
//!
//! # Lists are computed, not collected
//!
//! Every list this crate returns is in an order it computed: allocations by subject in byte order,
//! releases by number ascending, refusals naming the lowest number. State rows arrive in whatever
//! order the caller read them; nothing downstream can tell.
//!
//! # The CIDR arithmetic
//!
//! The block arithmetic is the crate's own, over [`std::net::Ipv4Addr`] and integers, because the
//! crate has no dependencies. It is exact at every prefix length:
//!
//! - a `/0` block holds 4294967296 addresses and is one slot when cut into `/0` slots;
//! - a `/31` block holds 2 addresses, both of them usable, and is 2 slots when cut into `/32` slots;
//! - a `/32` block holds 1 address, which is its own network and broadcast address;
//! - a `/0` block cut into `/32` slots holds 4294967296 slots, the last of them `255.255.255.255/32`.
//!
//! The mask of a prefix is computed without a `u32` shift by 32 - the shift that panics in a debug
//! build and answers zero in a release build - and the address count is computed in `u64`, because a
//! `/0` count does not fit anything narrower. `tests/cidr.rs` walks both ends, and the vectors carry
//! the reference's own counts for the same blocks.
//!
//! # Stricter than the reference
//!
//! A port that quietly repairs its source is not a port, so each change is named here, and each has
//! a row in `tests/vectors/reference.psv` that records **both** answers on one line - the
//! reference's, produced by running it, and this crate's. `// ported:` comments name the source
//! tests the approved paths come from.
//!
//! 1. **Allocation past the last slot is refused.** The reference checked the pool only when it
//!    rendered a block, so on a full pool `allocate` returned an index its own `cidr_for` then
//!    refused: the caller held an allocation it could not render, and the counter walked past the
//!    pool. Both answers: on a 256-slot pool already full, the reference answers `256` and its
//!    next render raises; this crate answers [`Refusal::PoolExhausted`] naming the pool.
//! 2. **A release record is kept.** The reference burnt a number only by leaving its counter above
//!    it, and deleted the live row without recording that the number had ever been used. A state
//!    carrying a low counter - a merge of two stores, a restored backup - therefore reissued burnt
//!    numbers, and adoption could not tell a released slot from a free one. Both answers: a state
//!    whose releases are 0 and 1 and whose counter is 0 answers `0` from the reference and `2` from
//!    this crate; adopting a released slot is `KeyError` there and [`Refusal::SlotBurned`] here.
//! 3. **Adoption of an unknown subject records the reported number.** The reference's nearest door
//!    raised, so adoption lived in a second stored CIDR per tenant - a second source of truth this
//!    ledger does not have. Both answers: adopting `10.200.7.0/24` into an empty ledger is
//!    `KeyError` there and `slot 7` here, and the next allocation is then 8 here, where the
//!    reference - having recorded nothing - answers 0.
//! 4. **Verifying a uid for an unknown subject refuses instead of allocating.** The reference
//!    allocated a fresh number and discarded the reported one, which is a silent renumber of an
//!    adopted account - the exact failure adoption exists to prevent. Both answers: `verify` an
//!    unknown subject reporting 25000 against a 20000-based pool answers `20000` from the reference
//!    and [`Refusal::NoAllocation`] here; [`UidLedger::adopt`] answers `25000`.
//! 5. **Absence is `None`, not the number zero.** The reference read a reported uid as truthy, so
//!    zero meant "nothing reported" and any other number was compared. Here `None` is absence and
//!    `Some(0)` is a report of zero, so a host reporting 0 against a recorded 20000 is refused
//!    rather than agreed with. Both answers: `ok 20000` there, [`Refusal::AccountConflict`] here.
//! 6. **A supplied state is validated.** The reference's state was a private mapping nothing
//!    checked: two subjects could hold one number, a number could sit outside the pool, and a
//!    number could be both live and released. [`SubnetLedger::from_state`] refuses all three, in the
//!    order stated above, because a state that contradicts itself is a caller bug worth seeing
//!    rather than a ledger worth trusting.
//!
//! # Kept as it was
//!
//! These are the reference's behaviours, pinned by ported tests so a future change has to argue with
//! them:
//!
//! - **A released subject that is allocated again gets a new number, not its old one.** The old
//!   number is burnt, so `allocate` after `release` walks past it.
//! - **Releasing a subject that holds nothing is a no-op** that records nothing and returns nothing.
//! - **An empty observation means nothing was reported**, and the recorded value is returned.
//! - **A reported block is read strictly**: host bits are refused, surrounding whitespace is refused,
//!   a bare address is its own `/32`, and a contiguous netmask is a prefix length.
//! - **The gid equals the uid**, derived from one allocation.
//! - **A merging state is lifted, not refused**: a counter below a live or released number is
//!   repaired by starting above it. Only contradictions are refused.
//!
//! # Not ported, and why
//!
//! - **The store seam, the lock and the reload.** The reference held a store handle, a re-entrant
//!   lock and a loaded flag, because it owned persistence. Persistence is the caller's here: state in
//!   by value, state out by value, and `&mut self` is the serialisation. A caller that shares a
//!   ledger between threads puts it behind their own lock, and a caller with a database writes the
//!   rows in their own transaction.
//! - **The retention stamp.** It recorded a storage lifecycle policy for the estate's document
//!   store. Nothing in an allocation rule reads it.
//! - **A default pool.** A pool this crate chose would be one a caller hands out by forgetting to
//!   configure anything, so the pool is always declared.
//! - **The exception classes.** Replaced by [`Refusal`], which carries a stable code, so a consumer
//!   routes on a code instead of on a class name.
//!
//! # Purity
//!
//! This crate is pure logic. It reads no environment variable, opens no file, no socket and no
//! process, holds no clock, and contains no `unsafe`. It has no dependencies at all. There are no
//! panicking assertions in `src/`: every value it cannot produce is a [`Refusal`].

#![deny(missing_docs)]

mod account;
mod cidr;
mod pool;
mod refusal;
mod state;
mod subnet;

pub use account::{Account, UidLedger, UidPool};
pub use cidr::{Cidr, addresses, mask};
pub use pool::Pool;
pub use refusal::{Refusal, StateFault};
pub use state::{Burn, LedgerState};
pub use subnet::{Slot, SubnetLedger};
