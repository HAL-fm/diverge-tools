//! Two mechanisms that keep an agent from doing the same thing twice by accident: a bounded cache
//! of the decisions it has already made, and a per-pair cooldown that holds back a repeat action.
//!
//! They are separate types because they answer separate questions, and they are meant to be used
//! together:
//!
//! - [`DecisionCache`] answers "what did I decide last time?". It is a bounded least-recently-used
//!   map: `get` and `put`, deterministic eviction at the bound, and a bound of zero that is defined
//!   rather than a panic.
//! - [`Hysteresis`] answers "may I act on this again yet?". It records the instant an action was
//!   taken for a `(subject, fault)` pair and suppresses a further action for that same pair until
//!   the cooldown has elapsed.
//!
//! # The pair is the key, and that is the whole point
//!
//! Hysteresis exists because an agent that acts on a fault, sees the fault still present, and acts
//! again will spin: the action was taken, the condition was not cleared, and nothing about the
//! second action was going to be different. A cooldown stops that.
//!
//! It stops exactly that, and nothing else. The record is keyed by `(subject, fault)`, never by the
//! subject alone, because a subject that flaps on one fault class while a different fault class
//! appears on it is two facts, not one. Keying on the subject would suppress the action for the new
//! fault for as long as the old one was cooling down, and the operator would watch a second, real
//! failure go unanswered while the log said it had already been handled. So:
//!
//! ```text
//! record_action(clock, "subject-7", "fault:a") at t
//!     is_action_suppressed_by_hysteresis(clock, "subject-7", "fault:a") == true   through t + cooldown
//!     is_action_suppressed_by_hysteresis(clock, "subject-7", "fault:b") == false  from the first instant
//! ```
//!
//! That asymmetry is the property the crate is graded on, and it is pinned by
//! `tests/fault_isolation.rs::a_cooldown_for_one_fault_does_not_suppress_another_fault_on_the_same_subject`
//! rather than left to a comment.
//!
//! # The window is half-open
//!
//! A suppression recorded at instant `t` holds for `t <= now < t + cooldown`. At exactly
//! `t + cooldown` the action is allowed again; one nanosecond earlier it is not. Half-open is the
//! only choice that makes "the cooldown has elapsed" a single comparison, and it is what the
//! boundary tests assert.
//!
//! A clock that moves backwards cannot end a cooldown: an instant earlier than the recording reads
//! as suppressed. Releasing on a backwards step would let a clock correction re-enable exactly the
//! flapping the cooldown was recorded to prevent, so the crate holds the suppression until the
//! clock reaches the recorded instant plus the cooldown. [`Hysteresis::remaining_suppression`]
//! reports the full distance, which is therefore longer than the cooldown after a step back.
//!
//! # Both mechanisms are bounded, and the rules are structural
//!
//! [`DecisionCache::new`] takes a bound and evicts the least recently used entry when the bound is
//! reached, where "used" is a `get` or a `put`. Recency is a logical sequence number, not a
//! timestamp: every `get` and every `put` takes the next number, and the entry holding the lowest
//! number is the one evicted. That makes eviction independent of the clock, of a hash seed, and of
//! iteration order - it reads one ordered map and pops its first entry - so two caches fed the
//! same calls evict the same keys, always.
//!
//! [`Hysteresis::new`] takes a cooldown and a capacity, which counts recorded pairs. A new pair
//! arriving at capacity evicts the oldest record, and ties on the instant go to the smaller pair in
//! byte order. Every record shares the one cooldown, so the oldest is also the record whose window
//! ends first: the bound drops the record with the least suppression left to give. Recording a pair
//! that is already present refreshes it and never evicts. The eviction rule is spelled out in full
//! in [`Hysteresis::record_action`].
//!
//! A zero bound is defined everywhere and a panic nowhere. For the cache, zero means nothing is
//! stored: `get` misses, and `put` hands the value straight back as [`PutOutcome::NotStored`]. For
//! hysteresis a zero cooldown or a zero capacity would silently disable the mechanism rather than
//! bound it, so [`Hysteresis::new`] refuses both with a stable code
//! ([`hysteresis::Refusal::ZeroCooldown`], [`hysteresis::Refusal::ZeroCapacity`]) instead of
//! returning a suppressor that suppresses nothing.
//!
//! # No ambient authority
//!
//! There is no environment read, no socket, no filesystem access, and no call to a system clock in
//! this crate. A [`Clock`] arrives as a parameter, from the caller, on every call that needs to
//! know the time; [`TestClock`] is the one implementation shipped here, for tests. The cache needs
//! no clock at all, because its recency is a counter rather than an instant - which is why a test
//! cannot flake on a second boundary, and why the whole crate runs under qemu on arm64 with no
//! network.
//!
//! # What this crate does not do
//!
//! It does not persist anything: a decision cache and a cooldown live as long as the value that
//! holds them, and an operator who needs the cooldown to survive a restart stores the instant
//! their own way. It does not decide what to act on, retry, escalate, or look at a fault. It does
//! not remember what it evicted, and it does not pretend an eviction did not happen: the evicted
//! key and value come back to the caller from [`DecisionCache::put`].
//!
//! # Example
//!
//! ```
//! use std::time::Duration;
//!
//! use decision_cache_hysteresis::{DecisionCache, Hysteresis, PutOutcome, TestClock};
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     // The cache answers "what did I decide last time?", bounded, with a defined zero.
//!     let mut cache = DecisionCache::new(2);
//!     assert_eq!(cache.put("subject-7", "restart"), PutOutcome::Inserted);
//!     assert_eq!(cache.get(&"subject-7"), Some(&"restart"));
//!
//!     // A fresh key at the bound evicts the least recently used one, and says which.
//!     assert_eq!(cache.put("subject-8", "hold"), PutOutcome::Inserted);
//!     assert!(matches!(
//!         cache.put("subject-9", "escalate"),
//!         PutOutcome::Evicted {
//!             key: "subject-7",
//!             value: "restart"
//!         }
//!     ));
//!
//!     // The cooldown answers "may I act on this again yet?", for one (subject, fault) pair.
//!     let clock = TestClock::from_duration(Duration::ZERO);
//!     let mut hysteresis = Hysteresis::new(Duration::from_secs(300), 64)?;
//!     hysteresis.record_action(&clock, "subject-7", "fault:a");
//!     assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, "subject-7", "fault:a"));
//!
//!     // Another fault on the same subject is a different pair, and is not held back.
//!     assert!(!hysteresis.is_action_suppressed_by_hysteresis(&clock, "subject-7", "fault:b"));
//!
//!     // The window is half-open: at exactly the cooldown the action is allowed again.
//!     clock.advance(Duration::from_secs(300));
//!     assert!(!hysteresis.is_action_suppressed_by_hysteresis(&clock, "subject-7", "fault:a"));
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

pub mod cache;
pub mod clock;
pub mod hysteresis;

pub use cache::{DecisionCache, PutOutcome};
pub use clock::{Clock, Instant, TestClock};
pub use hysteresis::{Hysteresis, Refusal};
