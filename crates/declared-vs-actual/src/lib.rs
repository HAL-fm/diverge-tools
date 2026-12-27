//! Declared versus actual: a diff, a fingerprint, a ledger and a freshness rule.
//!
//! A subject says what it is: these units are running, these ports are listening. A measurement says
//! what it is now. This crate compares the two and reports every place they disagree, as findings
//! that are fingerprinted, so the same finding seen again is the same finding.
//!
//! The class of fault this exists for is not a crash. It is the silence: "nothing is wrong" and
//! "nothing is arriving" look identical from a distance, and a report that cannot tell them apart
//! reads a broken collector as a healthy subject. Every decision here is shaped by that.
//!
//! # The rule: absence of evidence is never health
//!
//! A measurement is evidence about now only when it is **present**, **dated by a timestamp that
//! parses**, and **inside the window ending at the instant the caller supplied**. Anything else is
//! reported as a reason, and no reason is health:
//!
//! | what arrived | report | code |
//! |---|---|---|
//! | a measurement, parsed, `age <= window` | [`Freshness::Fresh`] | `fresh` |
//! | a measurement, parsed, older than the window | finding | `older_than_window` |
//! | a measurement dated after the instant judged | finding | `ahead_of_instant` |
//! | a measurement with no timestamp | finding | `missing_timestamp` |
//! | a measurement whose timestamp does not parse | finding | `unreadable_timestamp` |
//! | no measurement of a declared unit | finding | `unmeasured_subject` |
//!
//! Each of the five not-fresh arms has its own test in `tests/freshness.rs`, because they route
//! differently: an unmeasured subject and a broken collector are the same thing to this crate but
//! not to the person who has to fix it.
//!
//! The consequence, stated plainly: **a check cannot come back clean on evidence that was never
//! taken.** An unfresh measurement produces a finding of its own, so "no findings" is only reachable
//! through a present, parseable, in-window measurement in which every declared unit and listener was
//! met.
//!
//! # The fingerprint
//!
//! ```text
//! fingerprint = hex(sha256("<source>|<subject>|<evidence>"))
//! ```
//!
//! Three fields, a `|` between them, the full 32-byte SHA-256 digest, lowercase hex. Severity, kind,
//! the observed instant and the ledger state take no part, which is what makes a repeat recognisable.
//! The construction is the reference implementation's, character for character, and the digests in
//! `tests/vectors/` were produced by running it: the vector test recomputes every one of them here
//! and fails if a single one moves. See [`Fingerprint`] for the separator's inherited ambiguity and
//! why it is inherited rather than fixed.
//!
//! # The ledger
//!
//! [`merge`] folds a set of findings into a [`Ledger`]: a fingerprint already in the ledger is the
//! same entry with `count + 1` and state [`State::Recurring`]; a new fingerprint is [`State::New`];
//! an entry that is no longer found is [`State::Resolved`], kept rather than deleted, with
//! `resolved_at` stamped from the instant the caller supplied. One finding, one entry: a condition
//! that lasts a week is one row seen seven times, not seven rows.
//!
//! The ledger arrives as data and the merged result is returned. This crate never reads or writes a
//! path - see the deviations below.
//!
//! # Determinism
//!
//! The same inputs give the same output, whatever order they arrive in, in four places:
//!
//! - **Finding order** is severity (high, warning, info), then subject, then kind, then fingerprint.
//!   All four keys are properties of the finding's content, so permuting declarations or
//!   measurements cannot reorder the report.
//! - **Fingerprints** are a function of three content fields and nothing else.
//! - **Ledger order** is three groups - outstanding, resolved by this merge, already resolved -
//!   each in fingerprint order.
//! - **Finding selection**, when several are possible for one subject, is the fixed precedence in
//!   [`compare()`] and not the first check that ran. Among several refusals, the one with the lowest
//!   rank in the table below wins, and a tie is broken by the rendered refusal, so which fault is
//!   reported never depends on which arrived first either.
//!
//! `Display` for every type here is derived from those orders, so it is stable too.
//!
//! # Codes
//!
//! Findings carry a [`Kind`], which is the stable name of what was found:
//!
//! | kind | severity | what it says |
//! |---|---|---|
//! | `required-absent` | high | a required unit was measured and is not running |
//! | `listener-absent` | high | a declared listener was not among the ports measured |
//! | `optional-absent` | info | an optional unit is not running; reported, never escalated |
//! | `unmeasured` | warning | a declared unit was not measured at all |
//! | `evidence-not-fresh` | high | the measurement is not evidence about now |
//!
//! Every refusal carries a stable [`Refusal::code`], and a new fault gets a new code; none is
//! renamed:
//!
//! | code | rank | what happened |
//! |---|---|---|
//! | `malformed_subject` | 0 | a subject identifier that is empty, too long, not printable ASCII, or begins or ends with `/` |
//! | `duplicate_declaration` | 1 | two declarations for one subject |
//! | `empty_declaration` | 2 | a declaration with no units and no listeners |
//! | `malformed_unit` | 3 | a unit name that is not an identifier |
//! | `malformed_state` | 4 | a measured state word that is not an identifier |
//! | `malformed_process` | 5 | a process name that is not an identifier |
//! | `malformed_port` | 6 | port zero, which is not a port a process listens on |
//! | `duplicate_unit` | 7 | one unit declared twice |
//! | `duplicate_listener` | 8 | one port declared twice |
//! | `duplicate_measurement` | 9 | one unit measured twice in one collection |
//! | `undeclared_subject` | 10 | a collection about a subject nothing declared |
//! | `malformed_fingerprint` | 11 | a stored fingerprint that is not 64 lowercase hex digits |
//! | `malformed_record` | 12 | a stored ledger entry with a severity, kind or state code this version does not know |
//! | `duplicate_ledger_entry` | 13 | two ledger entries with one fingerprint |
//!
//! The rank is the selection order: when one input has several faults, the lowest rank is reported.
//!
//! # Deviations from the reference
//!
//! Each of these is a deliberate change, and each has a reason:
//!
//! 1. **No file I/O.** The reference's ledger merge took a path and rewrote a JSONL file. [`merge`]
//!    takes a [`Ledger`] and returns a [`Merge`]; the caller persists [`Merge::rows`]. Reason: a
//!    crate that touches the filesystem cannot be replayed at an instant, cannot run under the
//!    cross-target gate, and cannot be tested without a temporary directory. Nothing is lost: the
//!    rows are the same rows, and [`StoredRecord`] is the shape to write them in.
//! 2. **No clock.** The instant a check is judged at and the instant a resolution happens at both
//!    arrive as [`Timestamp`] values. Reason: a decision that reads a clock cannot be replayed.
//! 3. **An undated measurement is not dated now.** The reference filled a missing `observed` with
//!    the current time, which turned an undated collection into a fresh one - the exact fault this
//!    crate exists for. Here it is `missing_timestamp`, reported.
//! 4. **No collection.** The reference shelled out to `systemctl` and `ss` to take its own
//!    measurement. A probe is a side effect, so the [`Observation`] arrives as data. Reason: the
//!    crate holds decisions, not sensors, and the evidence command is carried so the measurement
//!    stays re-runnable.
//! 5. **No declaration file format.** The reference read a hand-rolled subset of a configuration
//!    file. Declarations are built as values here and validated at construction. Reason: the format
//!    was an estate's, and the rule it carried survives - a declaration that cannot be understood is
//!    refused with a code, never skipped.
//! 6. **No built-in fleet.** The reference defaulted to a fixed list of host names when none were
//!    given. Here the declaration set is the only membership, and there are no defaults at all. A
//!    collection about an undeclared subject is refused, so a stray reporter is a refusal rather than
//!    a note.
//! 7. **No command line and no exit codes.** The reference turned severity into a process exit code.
//!    [`Findings::escalates`] carries the same rule with the same three thresholds as a value; the
//!    caller owns the process.
//! 8. **`unmeasured` is its own kind.** The reference reported an unmeasured unit with the kind
//!    `required-absent` while its own comment said an unmeasured unit is not an absent one. The kind
//!    is now `unmeasured`, severity unchanged at warning. The fingerprint is unchanged, because the
//!    kind is not part of it.
//! 9. **A shortened label is prefixed `finding:`.** The reference prefixed the 16-hex-digit label
//!    with its own project name. That name is not available here; the digest and the 16 digits are
//!    unchanged.
//! 10. **Ambiguity is refused, not resolved by arrival order.** A duplicated measurement, a
//!     duplicated ledger entry and a duplicated declaration each refuse. The reference took the last
//!     one seen, which makes the answer depend on the order the input arrived in and therefore makes
//!     the merge non-deterministic.
//! 11. **An empty declaration is refused.** A declaration that declares no unit and no listener can
//!     never be met, only passed over, and passing over a contract is the silence this crate exists
//!     to remove.
//! 12. **Timestamps are typed and parsed strictly.** UTC only, whole seconds, real calendar dates.
//!     The reference carried text and never parsed it, so an unreadable timestamp was invisible.
//!
//! # Example
//!
//! ```
//! use declared_vs_actual::{
//!     Declaration, Declarations, Ledger, ListenerDeclaration, Observation, State, Threshold,
//!     Timestamp, UnitDeclaration, UnitMeasurement, Window, compare, merge,
//! };
//!
//! fn main() -> Result<(), declared_vs_actual::Refusal> {
//!     let declared = Declarations::new(vec![Declaration::new(
//!         "host-a",
//!         vec![UnitDeclaration::required("api.service")?],
//!         vec![ListenerDeclaration::new(8080, Some("app"))?],
//!     )?])?;
//!
//!     let measured = Observation::new(
//!         "host-a",
//!         Some("2023-11-14T22:13:20Z"),
//!         Some("collector run"),
//!         vec![UnitMeasurement::new("api.service", Some("failed"), false)?],
//!         vec![8080],
//!     )?;
//!
//!     // The instant the check is judged at is the caller's, never a clock.
//!     let now = Timestamp::from_secs(1_700_000_000);
//!     let findings = compare(&declared, &measured, Window::from_secs(3_600), now)?;
//!
//!     assert_eq!(findings.len(), 1);
//!     assert!(findings.escalates(Threshold::High));
//!
//!     // One finding, one entry: the first sighting is `new`.
//!     let merged = merge(&Ledger::empty(), &findings, now);
//!     assert_eq!(merged.rows().len(), 1);
//!     assert_eq!(merged.rows()[0].state(), State::New);
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod compare;
pub mod declaration;
pub mod finding;
pub mod fingerprint;
pub mod freshness;
pub mod ledger;
pub mod observation;
mod sha256;
pub mod timestamp;

pub use compare::compare;
pub use declaration::{
    Declaration, Declarations, ListenerDeclaration, MAX_IDENTIFIER_LEN, Port, Subject,
    UnitDeclaration,
};
pub use finding::{Finding, Findings, Kind, Severity, Threshold};
pub use fingerprint::{Fingerprint, HEX_LEN, LABEL_SUFFIX_LEN};
pub use freshness::{Evidence, Freshness, NotEvidence, Window};
pub use ledger::{Ledger, LedgerRecord, Merge, State, StoredRecord, merge};
pub use observation::{Observation, UnitMeasurement};
pub use timestamp::{Timestamp, TimestampFault};

/// Why an input was refused.
///
/// A refusal means nothing was judged: no finding was produced and no health statement exists either
/// way. That is the honest outcome when a declaration contradicts itself, when a name is not a name,
/// or when a collection is about a subject nobody declared.
///
/// Every variant carries a stable [`code`](Self::code) and a [`rank`](Self::rank). The rank is how
/// this crate answers "which fault do I report?" when one input has several: the lowest rank wins,
/// and a tie is broken by the rendered refusal. Reporting the first fault encountered instead would
/// make the refusal depend on the order the caller listed its input in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A subject identifier was not an identifier.
    MalformedSubject {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A unit name was not an identifier.
    MalformedUnit {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A measured state word was not an identifier.
    MalformedState {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A process name was not an identifier.
    MalformedProcess {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A port was not a port.
    MalformedPort {
        /// What arrived.
        found: u16,
    },
    /// A declaration declared no unit and no listener.
    EmptyDeclaration {
        /// The subject that declared nothing.
        subject: String,
    },
    /// One unit was declared twice.
    DuplicateUnit {
        /// The subject that declared it.
        subject: String,
        /// The unit.
        unit: String,
    },
    /// One port was declared twice.
    DuplicateListener {
        /// The subject that declared it.
        subject: String,
        /// The port.
        port: u16,
    },
    /// Two declarations named one subject.
    DuplicateDeclaration {
        /// The subject declared twice.
        subject: String,
    },
    /// One unit was measured twice in one collection.
    DuplicateMeasurement {
        /// The unit.
        unit: String,
    },
    /// A collection was about a subject nothing declared.
    UndeclaredSubject {
        /// The subject.
        subject: String,
    },
    /// A stored fingerprint was not a fingerprint.
    MalformedFingerprint {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A stored ledger entry carried a code this version does not know.
    MalformedRecord {
        /// Which field.
        field: &'static str,
        /// What arrived.
        found: String,
    },
    /// Two ledger entries carried one fingerprint.
    DuplicateLedgerEntry {
        /// The fingerprint.
        fingerprint: String,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MalformedSubject { .. } => "malformed_subject",
            Self::MalformedUnit { .. } => "malformed_unit",
            Self::MalformedState { .. } => "malformed_state",
            Self::MalformedProcess { .. } => "malformed_process",
            Self::MalformedPort { .. } => "malformed_port",
            Self::EmptyDeclaration { .. } => "empty_declaration",
            Self::DuplicateUnit { .. } => "duplicate_unit",
            Self::DuplicateListener { .. } => "duplicate_listener",
            Self::DuplicateDeclaration { .. } => "duplicate_declaration",
            Self::DuplicateMeasurement { .. } => "duplicate_measurement",
            Self::UndeclaredSubject { .. } => "undeclared_subject",
            Self::MalformedFingerprint { .. } => "malformed_fingerprint",
            Self::MalformedRecord { .. } => "malformed_record",
            Self::DuplicateLedgerEntry { .. } => "duplicate_ledger_entry",
        }
    }

    /// Its place in the selection order: a lower rank is reported first when several are present.
    #[must_use]
    pub const fn rank(&self) -> u8 {
        match self {
            Self::MalformedSubject { .. } => 0,
            Self::DuplicateDeclaration { .. } => 1,
            Self::EmptyDeclaration { .. } => 2,
            Self::MalformedUnit { .. } => 3,
            Self::MalformedState { .. } => 4,
            Self::MalformedProcess { .. } => 5,
            Self::MalformedPort { .. } => 6,
            Self::DuplicateUnit { .. } => 7,
            Self::DuplicateListener { .. } => 8,
            Self::DuplicateMeasurement { .. } => 9,
            Self::UndeclaredSubject { .. } => 10,
            Self::MalformedFingerprint { .. } => 11,
            Self::MalformedRecord { .. } => 12,
            Self::DuplicateLedgerEntry { .. } => 13,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedSubject { found, problem } => write!(
                f,
                "subject identifier {found:?} is not an identifier: {problem}"
            ),
            Self::MalformedUnit { found, problem } => {
                write!(f, "unit name {found:?} is not an identifier: {problem}")
            }
            Self::MalformedState { found, problem } => {
                write!(
                    f,
                    "measured state {found:?} is not an identifier: {problem}"
                )
            }
            Self::MalformedProcess { found, problem } => {
                write!(f, "process name {found:?} is not an identifier: {problem}")
            }
            Self::MalformedPort { found } => {
                write!(f, "port {found} is not a port a process listens on")
            }
            Self::EmptyDeclaration { subject } => write!(
                f,
                "{subject} declares no unit and no listener, so nothing can meet it"
            ),
            Self::DuplicateUnit { subject, unit } => {
                write!(f, "{subject} declares unit {unit} twice")
            }
            Self::DuplicateListener { subject, port } => {
                write!(f, "{subject} declares port {port} twice")
            }
            Self::DuplicateDeclaration { subject } => write!(
                f,
                "subject {subject} is declared twice, so its units and listeners are ambiguous"
            ),
            Self::DuplicateMeasurement { unit } => {
                write!(f, "unit {unit} was measured twice in one collection")
            }
            Self::UndeclaredSubject { subject } => write!(
                f,
                "subject {subject} has a collection but no declaration, so it cannot be reported as healthy"
            ),
            Self::MalformedFingerprint { found, problem } => {
                write!(f, "fingerprint {found:?} is not a fingerprint: {problem}")
            }
            Self::MalformedRecord { field, found } => write!(
                f,
                "stored ledger entry has {field} {found:?}, which this version does not know"
            ),
            Self::DuplicateLedgerEntry { fingerprint } => {
                write!(f, "ledger holds two entries for fingerprint {fingerprint}")
            }
        }
    }
}

impl std::error::Error for Refusal {}

/// Pick the one fault to report, by the declared rank and then by the rendered refusal.
///
/// Taking the first fault instead would make the answer depend on the order the caller built its
/// input in, which is the same non-determinism the rest of this crate is written to avoid.
pub(crate) fn select(faults: Vec<Refusal>) -> Option<Refusal> {
    faults.into_iter().min_by(|left, right| {
        left.rank()
            .cmp(&right.rank())
            .then_with(|| left.to_string().cmp(&right.to_string()))
    })
}
