//! Per-target write fan-out, and the ledger of where a submission actually landed.
//!
//! One submission is written to several independent targets. Each target is its own write: one
//! target refusing must never block, roll back or hide another target's acceptance, and the answer a
//! caller gets back must say, target by target, which of those two things happened. This crate holds
//! that fan-out and that answer.
//!
//! It is four ideas and one loop:
//!
//! - [`BackendWriter`] is the seam that performs one write to one target, and [`WriterSource`] hands
//!   one out per target. Both are the caller's to implement; this crate never opens a socket.
//! - [`Failure`] says what went wrong, and [`Markers`] - supplied by the caller - decide whether it
//!   is worth another attempt. See [the classification rule](#the-classification-rule).
//! - [`RetryPolicy`] bounds the attempts, [`Backoff`] computes the wait, and [`Sleeper`] is the seam
//!   that would wait. This crate never sleeps on its own, so a retry test costs no wall clock.
//! - [`Ledger`] is the per-target outcome of the fan-out, and [`SubmissionStatus`] is derived from
//!   it. `Partial` is a state of its own. See [what the aggregate
//!   says](#what-the-aggregate-says-and-what-it-refuses-to-say).
//!
//! # Synchronous on purpose: the shape change from the reference
//!
//! The reference implementation this crate ports fans out over an async coroutine: it awaits a
//! writer factory, awaits each write, sleeps the coroutine between attempts, and joins the lot with a
//! concurrency primitive before aggregating. This port is **synchronous** and has no executor
//! dependency at all. Three shapes changed and nothing else did:
//!
//! 1. the awaited protocol became [`BackendWriter`], a synchronous trait the caller implements;
//! 2. the awaited factory became [`WriterSource::writer_for`], called once per attempt, exactly as
//!    the reference calls its factory once per attempt;
//! 3. the coroutine sleep became [`Sleeper::sleep`], called only when another attempt is actually
//!    going to happen.
//!
//! Targets are attempted one after another rather than concurrently. A caller that wants
//! concurrency wraps a fan-out per target in whatever runtime it already has, or drives several
//! ledgers at once; this crate needs no runtime to be correct, and the ledger is the same either way
//! because it is sorted by target (see [determinism](#determinism)).
//!
//! # The classification rule
//!
//! A failure is either [`Class::Transient`] - another attempt might succeed - or
//! [`Class::Permanent`] - another attempt will fail the same way. The rule is applied in this order,
//! and the first step that answers wins:
//!
//! | step | the answer |
//! |---|---|
//! | the failure was declared transient or permanent by the writer | that declaration |
//! | the lowercased detail contains a caller-supplied marker | transient, naming the marker |
//! | nothing matched, or the caller supplied no markers at all | permanent |
//!
//! **Unclassified lands on the permanent side.** Retrying a fault nobody classified is how one bad
//! write becomes a storm against a target that is already unhappy; a caller that knows a fault is
//! worth retrying says so, by declaring the class or by supplying the marker.
//!
//! The detail and the markers are compared case-insensitively, as substrings, in the order the
//! caller listed them. Several markers can match one detail; the class is transient either way,
//! because a marker only exists to say "this is transient", so no two markers can disagree. What the
//! order decides is the **named** marker: [`Classification::matched`] reports the first marker in the
//! caller's own order that the detail contains, so the reason a failure was retried is stable and
//! does not depend on which marker happened to be checked first inside the crate. A declaration
//! always beats a marker, so a caller that knows better than its own vocabulary can say so.
//!
//! # Retry, backoff and the sleep seam
//!
//! [`RetryPolicy::new`] refuses a policy that permits no attempt: a budget of zero attempts would
//! mean a fan-out that never writes and reports every target abandoned without an attempt behind it.
//! A fan-out therefore makes at least one attempt per requested target.
//!
//! The reference's `max_retries` counts **total attempts**, not retries, whatever its name suggests:
//! `max_retries=3` writes at most three times, so the retries are two. [`RetryPolicy::max_attempts`]
//! is named for what it counts and the number is pinned against the reference's value in
//! `tests/vectors/`.
//!
//! After a transient failure on attempt `n`, the fan-out asks [`Backoff::delay`] for `n` and hands
//! the answer to [`Sleeper::sleep`] - but only when attempt `n + 1` exists. The wait before the
//! second attempt is [`DoublingBackoff`]`::new(base).delay(1)`, which is the base delay; the wait
//! before the third is twice that, and so on, saturating rather than wrapping. A caller that wants a
//! different curve implements [`Backoff`]; a caller that wants jitter, a cap or a budget computed
//! from a clock implements it there too, because the crate reads no clock and holds no timer.
//!
//! The sleep is a seam because a test that really waited would be a test nobody runs. The crate
//! calls [`Sleeper::sleep`] and returns; whether that waits, records, or does nothing is the
//! implementation's business. `tests/retry.rs` drives a one hour delay through a recording sleeper
//! and finishes instantly, which is the proof that the crate itself never waits.
//!
//! # What the aggregate says, and what it refuses to say
//!
//! [`Ledger::status`] is derived from the rows every time it is asked for; nothing is stored, so no
//! stored status can drift from the outcomes it claims to summarise. The rule is total over every
//! ledger, in this order:
//!
//! | the ledger | [`SubmissionStatus`] |
//! |---|---|
//! | no requested targets | [`SubmissionStatus::Pending`] |
//! | every requested target accepted | [`SubmissionStatus::Posted`] |
//! | some accepted, some not | [`SubmissionStatus::Partial`] |
//! | none accepted, at least one target has no result | [`SubmissionStatus::Pending`] |
//! | none accepted, every target has a result | [`SubmissionStatus::Failed`] |
//!
//! `Partial` is therefore reachable two ways, and both are partial publication: some targets
//! accepted while others refused permanently, and some targets accepted while others were abandoned
//! after their attempts. It is distinct from success because at least one target did not accept, and
//! distinct from failure because at least one did. The reference answers `pending` for
//! "accepted plus no result", reading the in-flight target as the more important fact; this port
//! answers `partial`, because a target that has already accepted is published whatever happens to
//! the rest, and an operator looking at `pending` may reasonably retry a submission that has already
//! landed somewhere. Both answers are recorded on one line in `tests/vectors/aggregate.json`. Every
//! other shape agrees with the reference.
//!
//! # Unknown is not success
//!
//! Three absences, three explicit decisions, none of them a success:
//!
//! - **An empty request** is [`SubmissionStatus::Pending`]. There is no target to have accepted, so
//!   "every target accepted" would be vacuous truth, and this crate does not report vacuous truth as
//!   a publication. An empty fan-out publishes nothing and says so.
//! - **A target with no result** is [`Outcome::Unreported`]. It is not dropped and it is not counted
//!   as a failure: the row is present, [`Ledger::unreported`] names it, and the aggregate cannot be
//!   [`SubmissionStatus::Posted`] while one exists. When every target is unreported the status is
//!   [`SubmissionStatus::Pending`]: no evidence either way.
//! - **A writer that could not be obtained** is a failed attempt at [`Stage::Writer`], classified by
//!   the same rule as a failed write and retried the same way. It is never a success and never a
//!   skipped target; [`TargetResult::stage`] says which half of the attempt stopped, so an operator
//!   can tell "the target refused" from "no writer was available for the target".
//!
//! A fourth follows from the same principle rather than from the reference: a writer that reports
//! success with a blank address is a success claim with no receipt, so it is treated as a permanent
//! failure at [`Stage::Write`] instead of being recorded as an acceptance.
//!
//! A target with no payload is [`Outcome::Skipped`]: never attempted, no writer asked for, and the
//! row says why. The reference fails such a target without calling the writer, and so does this port.
//!
//! # Determinism
//!
//! Rows are sorted by target as the ledger is built, and the requested list is sorted the same way,
//! so neither the aggregate nor the rendered summary depends on the order targets finished, the
//! order results were handed in, or the order the caller listed the targets. Two ledgers holding the
//! same rows compare equal and render identical bytes however they were assembled;
//! `tests/aggregate.rs` permutes three rows through all six orders and checks both.
//!
//! The target order is also the order attempts are made in, so two callers who list the same targets
//! get the same sequence of writes and the same sequence of waits. The wait values themselves come
//! from the caller's backoff, which is the caller's promise to be deterministic.
//!
//! # No ambient authority
//!
//! No socket, no file, no environment variable, no process, no clock, no timer, no executor. The
//! writer, the sleep and the backoff all arrive as parameters. What is left is arithmetic over
//! values, which is what lets the same tests run unchanged under emulated aarch64.
//!
//! # Refusals
//!
//! Every refusal carries a stable [`Refusal::code`], because a caller routes on it and a code that
//! moves between releases is a routing table that quietly stops working.
//!
//! | code | what happened |
//! |---|---|
//! | `malformed_target` | a target identifier that is empty, too long, not printable ASCII, or begins or ends with `/` |
//! | `duplicate_target` | one target listed twice, so one submission would be written there twice |
//! | `duplicate_result` | two rows for one target, so the aggregate would have to pick a winner |
//! | `unexpected_result` | a row about a target nobody requested |
//! | `inconsistent_attempts` | an acceptance or a failure with no attempt behind it, or a skip or an unreported row claiming one |
//! | `empty_detail` | a refusal or a skip with nothing to say about why |
//! | `empty_receipt` | an acceptance with no address |
//! | `zero_attempts` | a policy that would never attempt a write |
//! | `empty_marker` | a marker that is empty or only whitespace |
//! | `invalid_marker` | a marker that is not printable ASCII, is longer than [`MARKER_MAX_BYTES`], or carries surrounding whitespace |
//! | `duplicate_marker` | the same marker twice, which would make "which marker matched" ambiguous |
//!
//! # Example
//!
//! ```
//! use std::collections::BTreeMap;
//!
//! use fanout_ledger::{
//!     BackendWriter, Delay, DoublingBackoff, Failure, Markers, RetryPolicy, Sleeper, SubmissionStatus,
//!     Target, WriterSource, fan_out,
//! };
//!
//! struct Direct;
//!
//! impl BackendWriter<String> for Direct {
//!     fn write(&mut self, target: &Target, payload: &String) -> Result<String, Failure> {
//!         Ok(format!("https://{target}/post/{}", payload.len()))
//!     }
//! }
//!
//! struct One {
//!     writer: Direct,
//! }
//!
//! impl WriterSource<String> for One {
//!     fn writer_for(&mut self, _target: &Target) -> Result<&mut dyn BackendWriter<String>, Failure> {
//!         Ok(&mut self.writer)
//!     }
//! }
//!
//! struct NoWait;
//!
//! impl Sleeper for NoWait {
//!     fn sleep(&mut self, _delay: Delay) {}
//! }
//!
//! fn main() -> Result<(), fanout_ledger::Refusal> {
//!     let target = Target::parse("social.example")?;
//!     let mut payloads = BTreeMap::new();
//!     payloads.insert(target.clone(), "hello".to_owned());
//!
//!     // The vocabulary is the caller's, not the crate's.
//!     let markers = Markers::new(["timeout", "connection", "429"])?;
//!     let policy = RetryPolicy::new(3, DoublingBackoff::new(Delay::from_millis(200)), markers)?;
//!
//!     let ledger = fan_out(
//!         &[target],
//!         &payloads,
//!         &mut One { writer: Direct },
//!         &policy,
//!         &mut NoWait,
//!     )?;
//!     assert_eq!(ledger.status(), SubmissionStatus::Posted);
//!     assert!(ledger.unreported().next().is_none());
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod failure;
pub mod fanout;
pub mod ledger;
pub mod result;
pub mod retry;
pub mod writer;

pub use failure::{Class, Classification, Failure, Markers, Stage};
pub use fanout::fan_out;
pub use ledger::{Counts, Ledger, SubmissionStatus};
pub use result::{Outcome, TargetResult};
pub use retry::{Backoff, Delay, DoublingBackoff, RetryPolicy, Sleeper};
pub use writer::{BackendWriter, WriterSource};

/// The longest target identifier this crate accepts, in bytes.
pub const MAX_TARGET_BYTES: usize = 128;

/// The longest failure marker this crate accepts, in bytes.
pub const MARKER_MAX_BYTES: usize = 63;

/// The identifier of one target of a fan-out.
///
/// Validated once, at the boundary, so that a payload map and a ledger are keyed by something that
/// can be a key: not empty, not whitespace, no control character, no non-ASCII byte, no unbounded
/// length. Compared byte for byte and never normalised, because two targets that differ by a case or
/// a space are two targets, and folding them together is how one target's acceptance answers for
/// another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Target(String);

impl Target {
    /// Read a target identifier, refusing anything that is not one.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedTarget`] naming the problem: empty, longer than [`MAX_TARGET_BYTES`]
    /// bytes, a character that is not printable ASCII, or a leading or trailing `/`.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let problem = if text.is_empty() {
            Some("the target identifier is empty")
        } else if text.len() > MAX_TARGET_BYTES {
            Some("the target identifier is longer than 128 bytes")
        } else if !text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
            Some("the target identifier holds whitespace, a control character or a non-ASCII byte")
        } else if text.starts_with('/') || text.ends_with('/') {
            Some("the target identifier begins or ends with '/'")
        } else {
            None
        };
        match problem {
            Some(problem) => Err(Refusal::MalformedTarget {
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self(text.to_owned())),
        }
    }

    /// The identifier as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a fan-out, a row or a policy was refused.
///
/// A refusal means nothing was written on account of it: [`fan_out`] checks the whole target list
/// before the first attempt, so a refused fan-out has not touched a writer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The target identifier was not an identifier.
    MalformedTarget {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// One target was listed twice.
    DuplicateTarget(Target),
    /// Two rows for one target.
    DuplicateResult(Target),
    /// A row about a target that was not requested.
    UnexpectedResult(Target),
    /// An outcome and the attempt count behind it disagree.
    InconsistentAttempts {
        /// The target the row is about.
        target: Target,
        /// The outcome's own name.
        outcome: &'static str,
        /// The attempt count the row claimed.
        attempts: u32,
    },
    /// A refusal or a skip with no reason.
    EmptyDetail(Target),
    /// An acceptance with no address.
    EmptyReceipt(Target),
    /// A retry policy that would never attempt a write.
    ZeroAttempts,
    /// A marker that is empty or only whitespace.
    EmptyMarker,
    /// A marker that cannot be matched against a failure detail.
    InvalidMarker {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// The same marker listed twice.
    DuplicateMarker(String),
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MalformedTarget { .. } => "malformed_target",
            Self::DuplicateTarget(_) => "duplicate_target",
            Self::DuplicateResult(_) => "duplicate_result",
            Self::UnexpectedResult(_) => "unexpected_result",
            Self::InconsistentAttempts { .. } => "inconsistent_attempts",
            Self::EmptyDetail(_) => "empty_detail",
            Self::EmptyReceipt(_) => "empty_receipt",
            Self::ZeroAttempts => "zero_attempts",
            Self::EmptyMarker => "empty_marker",
            Self::InvalidMarker { .. } => "invalid_marker",
            Self::DuplicateMarker(_) => "duplicate_marker",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedTarget { found, problem } => write!(
                f,
                "target identifier {found:?} is not an identifier: {problem}"
            ),
            Self::DuplicateTarget(target) => write!(
                f,
                "target {target} is requested twice, so one submission would be written there twice"
            ),
            Self::DuplicateResult(target) => write!(
                f,
                "target {target} has two results, so the aggregate would have to pick a winner"
            ),
            Self::UnexpectedResult(target) => write!(
                f,
                "target {target} has a result but was not requested, so there is nothing to fold it into"
            ),
            Self::InconsistentAttempts {
                target,
                outcome,
                attempts,
            } => write!(
                f,
                "the {outcome} row for target {target} claims {attempts} attempts; an outcome that \
                 was attempted needs at least one, and an outcome that was not needs none"
            ),
            Self::EmptyDetail(target) => {
                write!(f, "the row for target {target} refuses without saying why")
            }
            Self::EmptyReceipt(target) => write!(
                f,
                "the row for target {target} reports an acceptance with no address, which is not \
                 evidence that a write landed"
            ),
            Self::ZeroAttempts => f.write_str(
                "a retry policy that permits no attempt would report every target abandoned without \
                 ever writing, so it is refused",
            ),
            Self::EmptyMarker => {
                f.write_str("a marker that is empty or whitespace only can never match a detail")
            }
            Self::InvalidMarker { found, problem } => {
                write!(f, "marker {found:?} is not usable: {problem}")
            }
            Self::DuplicateMarker(marker) => write!(
                f,
                "marker {marker:?} is listed twice, so which marker matched would be ambiguous"
            ),
        }
    }
}

impl std::error::Error for Refusal {}
