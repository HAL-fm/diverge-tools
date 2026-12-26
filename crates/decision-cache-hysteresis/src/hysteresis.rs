//! A per-`(subject, fault)` cooldown: one fault class going quiet for a while, and only that one.
//!
//! An agent that acts on a fault, observes the fault still present, and acts again will spin. The
//! second action is taken against the same condition as the first and clears nothing, so hysteresis
//! is the rule that after an action for a pair no further action for that pair is taken until a
//! cooldown has elapsed.
//!
//! # The key is the pair
//!
//! The record is keyed by `(subject, fault)`, never by the subject alone and never by the fault
//! alone. A subject that flaps on one fault class while a different fault class appears on it is
//! two facts, and a cooldown is a statement about one of them:
//!
//! ```text
//! record_action(clock, "subject-7", "fault:a")          at instant t
//! is_action_suppressed_by_hysteresis(clock, "subject-7", "fault:a")   true through t + cooldown
//! is_action_suppressed_by_hysteresis(clock, "subject-7", "fault:b")   false, from t
//! ```
//!
//! Keying on the subject would suppress the action for the second fault for as long as the first
//! was cooling down, and a second, real failure would go unanswered while the log said it had
//! already been handled. That is the failure this crate exists to avoid, so it is a test
//! (`tests/fault_isolation.rs`) rather than a paragraph.
//!
//! The two halves are stored as two nested maps rather than as one joined string, so the lookup
//! borrows the caller's `&str`s instead of allocating, and so `("s", "a:b")` cannot collide with
//! `("s:a", "b")`.
//!
//! # The window is half-open
//!
//! A record written at `t` suppresses for `t <= now < t + cooldown`. At exactly `t + cooldown` an
//! action is allowed. Anything else makes "has the cooldown elapsed" an interval problem instead of
//! a comparison.
//!
//! # A clock that steps back
//!
//! If `now` is earlier than the recorded instant, the pair reads as suppressed and
//! [`Hysteresis::remaining_suppression`] reports more than the cooldown. Releasing on a backwards
//! step would re-enable exactly the flapping the record was written to prevent, and a backwards
//! step is the one moment a caller cannot check by hand, so the crate fails in the direction that
//! suppresses. A clock whose step forward is beyond what a [`Duration`] can hold is treated the
//! same way: the end of the cooldown has not arrived.
//!
//! # The bound and its eviction rule
//!
//! Capacity counts recorded pairs. When a pair that is not already recorded arrives at capacity,
//! exactly one record is dropped: the record with the earliest instant, which is the oldest live
//! record. Ties on the instant (two actions taken at the same instant) are broken by the pair in
//! byte order, subject and then fault, so the choice never depends on iteration order or on how the
//! map happens to be arranged. Recording a pair that is already present refreshes its instant and
//! drops nothing.
//!
//! Every record in a value shares one cooldown, so the oldest record is also the one whose window
//! ends first. The bound therefore drops the record with the least suppression left to give, which
//! is the least it can cost: a bounded store that has to lose something should lose the thing that
//! was about to mean nothing.
//!
//! Dropping a live record ends that pair's suppression early. That is the price of a bound, and it
//! is why the capacity is refused at zero rather than accepted: a store that can hold nothing
//! suppresses nothing, and a suppressor that suppresses nothing while reporting success is worse
//! than one that refuses to be built.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use crate::clock::{Clock, Instant};

/// Why a cooldown could not be built.
///
/// Both variants name a configuration that would leave the mechanism in place by name and absent in
/// behaviour. They are refused at construction, where a caller can see them, rather than allowed to
/// become a cooldown that never suppresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The cooldown was zero, so every suppression would end at the instant it began.
    ZeroCooldown,
    /// The capacity was zero, so no pair could ever be recorded and nothing would be suppressed.
    ZeroCapacity,
}

impl Refusal {
    /// The stable code for this refusal.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::ZeroCooldown => "zero-cooldown",
            Self::ZeroCapacity => "zero-capacity",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ZeroCooldown => "a cooldown of zero suppresses nothing",
            Self::ZeroCapacity => "a capacity of zero suppresses nothing",
        })
    }
}

impl std::error::Error for Refusal {}

/// The instant each `(subject, fault)` pair last had an action taken for it, bounded in size.
///
/// Every method that needs the time of day takes a [`Clock`]; the crate calls no clock of its own.
/// See the [module docs](self) for the window, the backwards-step rule and the eviction rule.
#[derive(Debug, Clone)]
pub struct Hysteresis {
    cooldown: Duration,
    capacity: usize,
    records: BTreeMap<String, BTreeMap<String, Instant>>,
}

impl Hysteresis {
    /// A cooldown of `cooldown` holding at most `capacity` pairs.
    ///
    /// # Errors
    ///
    /// [`Refusal::ZeroCooldown`] when `cooldown` is zero and [`Refusal::ZeroCapacity`] when
    /// `capacity` is zero: either would produce a value that answers "not suppressed" for every
    /// pair while looking exactly like one that works.
    pub fn new(cooldown: Duration, capacity: usize) -> Result<Self, Refusal> {
        if cooldown.is_zero() {
            return Err(Refusal::ZeroCooldown);
        }
        if capacity == 0 {
            return Err(Refusal::ZeroCapacity);
        }
        Ok(Self {
            cooldown,
            capacity,
            records: BTreeMap::new(),
        })
    }

    /// The cooldown this value was built with.
    #[must_use]
    pub const fn cooldown(&self) -> Duration {
        self.cooldown
    }

    /// How many pairs this value can hold.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// How many pairs are recorded right now.
    ///
    /// A record whose cooldown has elapsed is still counted: it is still stored, it still occupies
    /// the bound, and it is the first thing eviction will drop.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.values().map(BTreeMap::len).sum()
    }

    /// Whether no pair is recorded at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.values().all(BTreeMap::is_empty)
    }

    /// Record that an action was taken for `(subject, fault)` at the clock's current instant.
    ///
    /// This arms the cooldown, or re-arms it: a pair already recorded has its instant replaced with
    /// this one, which is what makes a second action after a long gap hold back the next one for a
    /// full cooldown rather than for whatever was left of the first.
    ///
    /// At capacity, one record is dropped first, following the rule in the
    /// [module docs](self#the-bound-and-its-eviction-rule). Refreshing a pair never drops another.
    pub fn record_action(&mut self, clock: &dyn Clock, subject: &str, fault: &str) {
        let now = clock.now();
        if let Some(faults) = self.records.get_mut(subject)
            && let Some(recorded) = faults.get_mut(fault)
        {
            *recorded = now;
            return;
        }
        if self.len() >= self.capacity
            && let Some((dropped_subject, dropped_fault)) = self.eviction_candidate()
        {
            self.drop_record(&dropped_subject, &dropped_fault);
        }
        self.records
            .entry(subject.to_owned())
            .or_default()
            .insert(fault.to_owned(), now);
    }

    /// Remove one record, and the subject's map with it when it was the last fault under it.
    fn drop_record(&mut self, subject: &str, fault: &str) {
        if let Some(faults) = self.records.get_mut(subject) {
            faults.remove(fault);
            if faults.is_empty() {
                self.records.remove(subject);
            }
        }
    }

    /// Whether a further action for `(subject, fault)` is suppressed right now.
    ///
    /// True while `now < recorded + cooldown`, and false for a pair that has never been recorded.
    /// The answer is about that pair and no other: a cooldown for `(subject, "fault:a")` never
    /// makes this true for `(subject, "fault:b")`, which is the property the crate is for.
    ///
    /// A clock reading earlier than the recorded instant reads as suppressed; see
    /// [the module docs](self#a-clock-that-steps-back).
    #[must_use]
    pub fn is_action_suppressed_by_hysteresis(
        &self,
        clock: &dyn Clock,
        subject: &str,
        fault: &str,
    ) -> bool {
        self.remaining_suppression(clock, subject, fault).is_some()
    }

    /// How long until a further action for `(subject, fault)` is allowed again.
    ///
    /// `None` when nothing suppresses the pair: never recorded, or recorded long enough ago that
    /// the cooldown has elapsed. `Some(Duration::ZERO)` is unreachable, because the window is
    /// half-open: the instant the remaining time reaches zero, the pair is no longer suppressed and
    /// this returns `None`.
    ///
    /// A clock earlier than the recorded instant reports the full distance from that reading to the
    /// end of the window, which is longer than the cooldown. A window whose end is beyond what a
    /// [`Duration`] can hold reports [`Duration::MAX`].
    #[must_use]
    pub fn remaining_suppression(
        &self,
        clock: &dyn Clock,
        subject: &str,
        fault: &str,
    ) -> Option<Duration> {
        let recorded = *self.records.get(subject)?.get(fault)?;
        let now = clock.now();
        if self.has_elapsed(recorded, now) {
            return None;
        }
        match recorded.checked_add(self.cooldown) {
            Some(end) => Some(end.since_origin().saturating_sub(now.since_origin())),
            None => Some(Duration::MAX),
        }
    }

    /// Whether the window opened at `recorded` has closed by `now`.
    fn has_elapsed(&self, recorded: Instant, now: Instant) -> bool {
        match recorded.checked_add(self.cooldown) {
            Some(end) => now >= end,
            // An end that a Duration cannot hold has not arrived.
            None => false,
        }
    }

    /// The pair a new record would drop at capacity: the oldest record, ties on the instant going
    /// to the smaller pair in byte order.
    ///
    /// Every record in a value shares one cooldown, so the oldest record is also the one whose
    /// window ends first: the bound always drops the record with the least suppression left to
    /// give. Ties on the instant are possible - two actions taken at the same instant - and are
    /// broken by the pair rather than by iteration order, which is what makes the choice
    /// reproducible.
    fn eviction_candidate(&self) -> Option<(String, String)> {
        let mut oldest: Option<(&str, &str, Instant)> = None;
        for (subject, faults) in &self.records {
            for (fault, recorded) in faults {
                let candidate = (subject.as_str(), fault.as_str(), *recorded);
                if is_older(candidate, oldest) {
                    oldest = Some(candidate);
                }
            }
        }
        oldest.map(|(subject, fault, _)| (subject.to_owned(), fault.to_owned()))
    }
}

/// Whether `candidate` sorts before `incumbent`, by instant and then by pair.
fn is_older(candidate: (&str, &str, Instant), incumbent: Option<(&str, &str, Instant)>) -> bool {
    match incumbent {
        None => true,
        Some(current) => {
            (candidate.2, candidate.0, candidate.1) < (current.2, current.0, current.1)
        }
    }
}
