//! Dead letters: the outcome that could not be completed, the one decision about it, and the retry
//! that did not touch it.
//!
//! An outcome that cannot be completed has to go somewhere, and where it goes decides whether
//! anybody can act on it later. The usual dead-letter table gets three things wrong, and this crate
//! is built around not getting them wrong.
//!
//! * **The decision is recorded twice.** Two rows saying "abandoned" and "retried" for the same
//!   outcome is not a record of a decision, it is a record of two opinions, and the second one wins
//!   by being written later. [`Disposition`] is keyed by outcome and the store refuses a second one,
//!   so "what was decided" has exactly one answer or none - never a tie.
//! * **The retry is the original, rewritten.** A row that is updated in place loses what the first
//!   attempt saw, and an audit that reads it later reads the retry's version of events. Here a
//!   requeue appends a **new** record whose [`linked_id`](DeadLetter::linked) names the original, and
//!   the original is never written again.
//! * **The notice is the row.** A message shown to a person is assembled from the fields somebody
//!   remembered to strip. [`NoticeBody`] is built only from fields the caller put on an
//!   [`AllowList`], so internal detail is absent by construction rather than by care.
//!
//! # The four ideas
//!
//! - A [`DeadLetter`] is one record of one outcome: what it was (its identifier and the fields that
//!   describe it), why it landed here (a coded [`Reason`]), and what happened next (its
//!   [`State`] - it landed, or another attempt was asked for).
//! - A [`Disposition`] is the one decision taken about that outcome: [`Decision::Requeued`] or
//!   [`Decision::Abandoned`], with the instant it was taken. [`DispositionView`] is the view of the
//!   outcome that a person reads: the chain of records, the reason the outcome landed, and the
//!   decision if there is one.
//! - A [`linked_id`](DeadLetter::linked) is the link from a retry to the original. See the linking
//!   rule below.
//! - A requeue asks for another attempt. [`DeadLetters::requeue`] appends a retry and returns it.
//!
//! Behind all four is one seam: [`DlqStore`], two methods - load the queue at a revision, save the
//! queue conditionally on that revision - with [`MemoryStore`] as the in-memory implementation for
//! tests.
//!
//! # The linking rule
//!
//! **Every retry links to the original, not to the record it was requeued from.** A chain is a flat
//! set of records that all name the same original, so one hop reads the whole chain and no walk of
//! unknown depth is needed to find out what an attempt descends from. The identifier of a retry is
//! `<original id>#<attempt>`: derived from the original and the attempt number, so the crate owns no
//! counter and the identifier does not depend on the wall clock.
//!
//! A retry inherits the original's outcome, reason and fields. The outcome did not change - only the
//! attempt did - so a notice about the third attempt says what a notice about the first one said.
//!
//! # One root per outcome
//!
//! An outcome lands once. Every further attempt arrives through a requeue, which is what makes the
//! attempt numbers a contiguous run and the chain one root with N leaves. Recording a second root
//! for an outcome already in the queue is [`Refusal::OutcomeAlreadyLanded`] rather than a second
//! chain: two roots for one outcome is the same ambiguity as two dispositions, one level down.
//!
//! # What fails closed
//!
//! - **An empty or malformed identifier** - a record's id or its outcome: an empty string, text
//!   with surrounding or inner whitespace, a control character, or more than 128 bytes. An
//!   identifier nothing can name is not one a store can key on.
//! - **An empty or malformed name** - a reason code or a field name that is not a lowercase slug.
//! - **A malformed instant** - [`Refusal::InvalidTimestamp`]. Instants arrive as text and are
//!   checked for shape (RFC 3339, a real calendar date, a mandatory offset, no leap second guess).
//! - **A field with no value** - a notice line that reads `target: ` is a line that told the reader
//!   nothing and looked like it did.
//! - **A repeated field or a repeated allowance** - one name, one value, one place in a notice;
//!   the second occurrence is refused rather than silently winning.
//! - **A second disposition, a second root, an unknown record or outcome** - see above and
//!   [`Refusal`].
//! - **A requeue after an abandonment** - [`Refusal::OutcomeAbandoned`]. A decision not to try
//!   again is a decision; a retry written after it makes "what was decided" ambiguous in exactly the
//!   way the disposition exists to prevent.
//! - **A lost write** - [`Refusal::Conflict`]. The store is a compare-and-swap seam: two writers
//!   that raced produce one winner and one refusal instead of one silent overwrite.
//!
//! # No ambient authority
//!
//! No clock, no environment, no socket, no filesystem. Instants arrive as parameters and are checked
//! for shape; the store is whatever the caller passes in, and the in-memory one exists so a test
//! needs nothing else. That is what lets the same tests run under qemu on arm64.
//!
//! ```
//! use disposition_dlq::{
//!     AllowList, DeadLetter, DeadLetters, Decision, Disposition, MemoryStore, Reason,
//! };
//!
//! let letters = DeadLetters::new(MemoryStore::new());
//! let record = DeadLetter::landed(
//!     "out-1",
//!     "out-1",
//!     Reason::new("upstream_timeout").expect("a coded reason"),
//!     "2026-12-26T10:00:00Z",
//!     [("target", "payments"), ("internal.trace", "tr-9f2a")],
//! )
//! .expect("a record");
//! letters.land(record).expect("the outcome lands");
//!
//! // A requeue appends a retry that names the original; the original is untouched.
//! let retry = letters
//!     .requeue("out-1", "2026-12-26T10:05:00Z")
//!     .expect("another attempt");
//! assert_eq!(retry.linked_id(), Some("out-1"));
//! assert_eq!(retry.attempt(), 2);
//!
//! // A notice carries the allow-listed field and nothing else.
//! let allow = AllowList::new(["target"]).expect("an allow list");
//! let notice = letters.notice("out-1", &allow).expect("a notice");
//! assert_eq!(notice.text(), "target: payments");
//!
//! // One decision, and only one.
//! let decision = Disposition::new("out-1", Decision::Requeued, "2026-12-26T10:05:01Z")
//!     .expect("a disposition");
//! letters.decide(decision).expect("the decision is recorded");
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod disposition;
pub mod notice;
pub mod record;
pub mod store;

mod time;

pub use disposition::{Decision, Disposition, DispositionView};
pub use notice::{AllowList, NoticeBody, NoticeLine};
pub use record::{DeadLetter, Reason, State};
pub use store::{DeadLetters, DlqStore, MemoryStore, Queue, QueueRevision, StoreError};

/// The longest identifier this crate accepts, in bytes.
///
/// A record identifier is a key in a map and appears in every log line about that record; a cap
/// keeps a store from being filled with one enormous identifier and keeps the derived retry
/// identifier (`<original>#<attempt>`) inside the same bound for every original a caller can build.
pub const IDENTIFIER_MAX_BYTES: usize = 128;

/// The longest name (a reason code, a field name, an allowance) this crate accepts, in bytes.
pub const NAME_MAX_BYTES: usize = 63;

/// Why an operation was refused.
///
/// Every variant carries a stable [`code`](Self::code): a refusal is read by a caller that has to
/// route it - retry, dead-letter, tell a person - and a code that moves between releases is a
/// routing table that silently stops working. A new refusal gets a new code; none is renamed.
///
/// A refusal is never a maybe. It means the store holds nothing it did not already hold, so the
/// caller has no permission to act on the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A required string was empty or whitespace only.
    EmptyField(String),
    /// An identifier was empty, carried whitespace or a control character, or was too long.
    InvalidToken {
        /// The field the token was in.
        field: String,
        /// The token itself.
        token: String,
    },
    /// A name (a reason code, a field name, an allowance) was not a lowercase slug.
    InvalidName {
        /// What kind of name it was, for the message.
        kind: String,
        /// The name itself.
        name: String,
    },
    /// An instant was not an RFC 3339 timestamp with a real date, a real time and an offset.
    InvalidTimestamp {
        /// The field the instant was in.
        field: String,
        /// The text itself.
        text: String,
        /// The first thing wrong with it.
        problem: &'static str,
    },
    /// One record listed the same field name twice.
    DuplicateField(String),
    /// A record identifier the store already holds was recorded again.
    DuplicateRecord(String),
    /// An outcome that already has a record was landed again, making a second root.
    OutcomeAlreadyLanded(String),
    /// An outcome that already has a disposition was decided again.
    DuplicateDisposition(String),
    /// A record identifier nothing in the store holds was asked about.
    UnknownRecord(String),
    /// An outcome nothing in the store holds was decided or viewed.
    UnknownOutcome(String),
    /// A decision not to try again is in force, so a requeue was refused.
    OutcomeAbandoned(String),
    /// The attempt number is exhausted, so no further retry can be numbered.
    AttemptExhausted,
    /// A record that is a retry was offered as an original, so it was refused.
    ///
    /// A retry links to the record it retries and is created by [`Queue::requeue`]. A record that
    /// carries a link, or is numbered past the first attempt, is not an original and must not enter the
    /// queue as one: landing it would put a retry in the chain with no original beneath it, which is the
    /// one shape the linking rule exists to make impossible.
    RetryAsRoot(String),
    /// An allow list named no fields, so no notice could ever be built from it.
    EmptyAllowance,
    /// An allow list named the same field twice.
    DuplicateAllowance(String),
    /// No allow-listed field was present on the record, so the notice would be empty.
    EmptyNotice,
    /// Another write landed first, so this one was not applied.
    Conflict,
    /// The store behind the queue could not be read or written.
    Store(StoreError),
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyField(_) => "empty_field",
            Self::InvalidToken { .. } => "invalid_token",
            Self::InvalidName { .. } => "invalid_name",
            Self::InvalidTimestamp { .. } => "invalid_timestamp",
            Self::DuplicateField(_) => "duplicate_field",
            Self::DuplicateRecord(_) => "duplicate_record",
            Self::OutcomeAlreadyLanded(_) => "outcome_already_landed",
            Self::DuplicateDisposition(_) => "duplicate_disposition",
            Self::UnknownRecord(_) => "unknown_record",
            Self::UnknownOutcome(_) => "unknown_outcome",
            Self::OutcomeAbandoned(_) => "outcome_abandoned",
            Self::AttemptExhausted => "attempt_exhausted",
            Self::RetryAsRoot(_) => "retry_as_root",
            Self::EmptyAllowance => "empty_allowance",
            Self::DuplicateAllowance(_) => "duplicate_allowance",
            Self::EmptyNotice => "empty_notice",
            Self::Conflict => "conflict",
            Self::Store(_) => "store_failure",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField(field) => {
                write!(
                    f,
                    "the required field {field:?} is empty or whitespace only"
                )
            }
            Self::InvalidToken { field, token } => write!(
                f,
                "{field} {token:?} is not a non-empty printable ASCII token of at most \
                 {IDENTIFIER_MAX_BYTES} bytes with no spaces"
            ),
            Self::InvalidName { kind, name } => write!(
                f,
                "the {kind} {name:?} is not a lowercase slug of at most {NAME_MAX_BYTES} bytes"
            ),
            Self::InvalidTimestamp {
                field,
                text,
                problem,
            } => write!(
                f,
                "{field} {text:?} is not an RFC 3339 timestamp: {problem}"
            ),
            Self::DuplicateField(name) => {
                write!(f, "the field {name:?} is listed twice on one record")
            }
            Self::DuplicateRecord(id) => write!(
                f,
                "a record {id} is already held; a record is append-only and is never rewritten"
            ),
            Self::OutcomeAlreadyLanded(outcome) => write!(
                f,
                "the outcome {outcome} has already landed; a further attempt is a requeue, so \
                 every chain has exactly one original"
            ),
            Self::DuplicateDisposition(outcome) => write!(
                f,
                "the outcome {outcome} already has a disposition; a second decision would make \
                 what was decided ambiguous, so it is refused"
            ),
            Self::UnknownRecord(id) => {
                write!(f, "no record {id} in the queue; a reference must resolve")
            }
            Self::UnknownOutcome(outcome) => {
                write!(
                    f,
                    "no outcome {outcome} in the queue; a decision must have a subject"
                )
            }
            Self::OutcomeAbandoned(outcome) => write!(
                f,
                "the outcome {outcome} was decided as abandoned; a decision not to try again is \
                 a decision, so no retry is appended after it"
            ),
            Self::AttemptExhausted => {
                f.write_str("the attempt number is exhausted; no further retry can be numbered")
            }
            Self::RetryAsRoot(id) => write!(
                f,
                "the record {id:?} is a retry, and a retry is created by requeue rather than landed as an \
                 original"
            ),
            Self::EmptyAllowance => f.write_str(
                "an allow list that names no field can never produce a notice, so it is refused",
            ),
            Self::DuplicateAllowance(name) => {
                write!(f, "the allow list names {name:?} twice")
            }
            Self::EmptyNotice => f.write_str(
                "no allow-listed field is present on the record, so the notice would be empty",
            ),
            Self::Conflict => f.write_str(
                "another write landed first, so this one was not applied; reload and decide again",
            ),
            Self::Store(error) => write!(f, "the queue could not be used: {error}"),
        }
    }
}

impl std::error::Error for Refusal {}

impl From<StoreError> for Refusal {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// Refuse an empty required string, naming the field.
pub(crate) fn require(field: &str, value: &str) -> Result<(), Refusal> {
    if value.trim().is_empty() {
        Err(Refusal::EmptyField(field.to_owned()))
    } else {
        Ok(())
    }
}

/// Refuse a token that is not a printable ASCII identifier: non-empty, no whitespace, bounded.
pub(crate) fn check_token(field: &str, token: &str) -> Result<(), Refusal> {
    require(field, token)?;
    let valid = token.len() <= IDENTIFIER_MAX_BYTES
        && token.bytes().all(|byte| (0x21..=0x7e).contains(&byte));
    if valid {
        Ok(())
    } else {
        Err(Refusal::InvalidToken {
            field: field.to_owned(),
            token: token.to_owned(),
        })
    }
}

/// Refuse a name that is not a lowercase slug: `[a-z0-9][a-z0-9._-]*`, bounded.
pub(crate) fn check_name(kind: &str, name: &str) -> Result<(), Refusal> {
    require(kind, name)?;
    let mut bytes = name.bytes();
    let starts_well = bytes
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit());
    let rest_well = bytes.all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
    });
    if starts_well && rest_well && name.len() <= NAME_MAX_BYTES {
        Ok(())
    } else {
        Err(Refusal::InvalidName {
            kind: kind.to_owned(),
            name: name.to_owned(),
        })
    }
}
