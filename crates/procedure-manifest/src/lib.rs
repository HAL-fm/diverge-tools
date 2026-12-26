//! A procedure declared as data, and everything derived from that declaration by one rule.
//!
//! A procedure is a declaration: an identifier and a list of steps. A step declares the pre-hooks
//! and post-hooks that run around it, and the child procedures it invokes. Nothing here executes a
//! step's work - the work sits behind [`StepBody`], the hooks behind [`HookRunner`], the queue
//! behind [`BackflowStore`] - and nothing here reads a clock, a counter, a random source, the
//! environment, a file or a socket. A run is therefore a function of the declaration and of what the
//! caller passed in, which is what makes the same declaration, run twice, produce the same
//! identities, the same evidence and the same queue.
//!
//! # Declared steps, and nothing implied
//!
//! [`Procedure::step`] answers only for a step the procedure declares. A name it does not declare is
//! [`Refusal::UndeclaredStep`]: not an empty plan, not a default step, not a best guess at the
//! nearest name. There is no fallback path in [`Runner::run`], because a procedure that silently ran
//! a step nobody declared would be a procedure whose declaration is not the record of what it did.
//!
//! # The identities, and the rule that derives them
//!
//! Four identities are derived from a declaration, and the derivation is stated in full in
//! [`identity`]:
//!
//! * [`ProcedureIdentity`] - the whole declaration, canonically written out;
//! * [`StepIdentity`] - the procedure identity and the step's position;
//! * [`ChildIdentity`] - the step identity, the child's position and the child procedure's name;
//! * [`LeaseIdentity`] - the step identity and the declared holder.
//!
//! A fifth, [`BackflowIdentity`], keys one queue entry, and is derived the same way from the
//! failure it describes.
//!
//! An identity is the canonical **text** of the declaration it names, not a digest of it: the fields
//! are joined with a length in front of each one, so a reader can decode the text without a
//! delimiter and without lookahead, and one text decodes to exactly one field list. That makes the
//! derivation injective - the same declaration always yields the same identity, and two
//! declarations that differ anywhere yield different ones, with no collision possible rather than
//! merely improbable. A digest was refused for exactly that reason: none of them can promise it.
//!
//! No field is a clock reading, a counter or a random value. A lease is not numbered per claim,
//! because numbering it would need a counter the crate does not own; it is derived from the step and
//! the holder, so the same holder claiming the same step twice derives the same lease, which is what
//! makes a duplicate claim visible instead of minting a second lease.
//!
//! # Hook plans over generic roles
//!
//! A hook is declared per step under a [`Role`] and a name, and a role is data: [`ROLE_AUTHORITY`],
//! [`ROLE_CRITERIA`] and [`ROLE_EVIDENCE`] name the three the contract names, and any other
//! lowercase slug works identically because nothing in this crate enumerates roles, interprets them
//! or gives any of them a special path. [`Plan`] lists a step's pre-hooks and post-hooks in the order
//! they were declared, and a plan built twice from one declaration lists them the same way twice.
//!
//! # Evidence on both outcomes
//!
//! Every executed step answers a [`StepOutcome`], and an outcome cannot exist without an
//! [`Evidence`]: the struct holds the evidence by value, its only constructor is
//! [`StepOutcome::recorded`], and that constructor is not public. There is no success path that skips
//! the record and no failure path that defers it, because there is no second way to make the value.
//! Evidence carries the step identity, the status, a coded reason and, when a hook refused, the hook
//! and the stage it was declared in.
//!
//! # The backflow queue
//!
//! A failed step is enqueued in the [`BackflowStore`] its runner was given, keyed by the entry's own
//! derived [`BackflowIdentity`]. Draining answers every entry in ascending byte order of that
//! identity and empties the queue, so a second drain answers nothing: the entries come back once,
//! in an order that depends on the entries and not on the order they were queued in.
//! [`MemoryBackflow`] is the in-memory implementation, with the same rules a durable store owes.
//!
//! # What fails closed
//!
//! * An undeclared step - [`Refusal::UndeclaredStep`].
//! * A hook that refuses, or a body that does: the step stops where the refusal happened, the
//!   outcome is a failure, the refusal is recorded as evidence, and the entry is queued. A post-hook
//!   refusal fails the step even though the work was done, because the step declared what must run
//!   after it.
//! * A queue that cannot be written - [`Refusal::BackflowUnrecorded`], which carries the outcome so
//!   a failed step's evidence is never lost to a store fault.
//! * A malformed declaration: no steps at all, a repeated step name, a hook name declared twice on
//!   one step, a repeated child, an empty or non-slug name, an empty identity text.
//! * An identity read back from text that is not this kind of identity in canonical form.
//!
//! # No ambient authority
//!
//! No environment, no filesystem, no socket, no clock, no process. Every side effect arrives behind
//! a trait this crate declares and takes an implementation of, which is also what lets the same
//! tests run under qemu on arm64.
//!
//! ```
//! # fn main() -> Result<(), procedure_manifest::Refusal> {
//! use procedure_manifest::{
//!     BackflowStore, Fault, Hook, HookRunner, MemoryBackflow, Procedure, ROLE_AUTHORITY, Runner,
//!     Stage, Step, StepBody, StepRef,
//! };
//!
//! let step = Step::new("collect")?
//!     .with_pre_hook(Hook::new(ROLE_AUTHORITY, "scope")?)?
//!     .with_post_hook(Hook::new("evidence", "record")?)?;
//! let procedure = Procedure::new("onboarding", [step])?;
//!
//! struct Hooks;
//! impl HookRunner for Hooks {
//!     fn run(&self, _step: &StepRef<'_>, _stage: Stage, _hook: &Hook) -> Result<(), Fault> {
//!         Ok(())
//!     }
//! }
//!
//! /// A body that carries the fault it will answer with.
//! struct Body {
//!     fault: Fault,
//! }
//!
//! impl StepBody for Body {
//!     fn perform(&self, _step: &StepRef<'_>) -> Result<(), Fault> {
//!         Err(self.fault.clone())
//!     }
//! }
//!
//! let queue = MemoryBackflow::new();
//! let runner = Runner::new(&procedure, &queue);
//! let body = Body {
//!     fault: Fault::new("no_readings")?,
//! };
//! let outcome = runner.run("collect", &Hooks, &body)?;
//!
//! assert!(outcome.is_failure());
//! assert_eq!(outcome.evidence().code(), "no_readings");
//! let drained = queue.drain()?;
//! assert_eq!(drained.len(), 1);
//! assert_eq!(drained[0].code(), "no_readings");
//! # Ok(())
//! # }
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod backflow;
pub mod identity;
pub mod manifest;
pub mod outcome;
pub mod run;

pub use backflow::{BackflowEntry, BackflowStore, MemoryBackflow, StoreError};
pub use identity::{
    BackflowIdentity, ChildIdentity, LeaseIdentity, ProcedureIdentity, StepIdentity,
};
pub use manifest::{
    Child, Hook, Plan, Procedure, ROLE_AUTHORITY, ROLE_CRITERIA, ROLE_EVIDENCE, Role, Stage, Step,
    StepRef,
};
pub use outcome::{Evidence, Fault, HookRecord, Status, StepOutcome};
pub use run::{HookRunner, Runner, StepBody};

/// The longest name this crate accepts, in bytes.
///
/// A name is a procedure identifier, a step name, a role, a hook name, a child procedure or a coded
/// reason. They are lowercase slugs and they end up inside an identity, which is text a log line and
/// a store key carry, so the bound is the same one the rest of the workspace uses.
pub const NAME_MAX_BYTES: usize = 63;

/// The longest token this crate accepts, in bytes.
///
/// A token is free-form printable ASCII with no whitespace - a holder is one - and it is bounded for
/// the same reason a name is.
pub const TOKEN_MAX_BYTES: usize = 128;

/// Why an operation was refused.
///
/// Every variant carries a stable [`code`](Self::code): a caller routes a refusal - fix the
/// declaration, widen a store, page somebody - and a code that moves between releases is a routing
/// table that silently stops working. A new refusal gets a new code; none is renamed.
///
/// A refusal is never a partial answer. `Err` from a run means no outcome was produced, so a caller
/// cannot mistake a refused step for a step that ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A required string was empty or whitespace only.
    EmptyField(String),
    /// A name was not a lowercase slug, or was longer than [`NAME_MAX_BYTES`].
    InvalidName {
        /// What kind of name it was, for the message.
        kind: String,
        /// The name itself.
        name: String,
    },
    /// A token was empty, carried whitespace or a control character, or was too long.
    InvalidToken {
        /// The field the token was in.
        field: String,
        /// The token itself.
        token: String,
    },
    /// An identity text was not this kind of identity in the canonical form that was derived.
    ///
    /// The form is checked, not trusted: a text of another kind, a number with a leading zero, a
    /// length that overruns the text and trailing bytes are all refused, so the identities read back
    /// are exactly the identities this crate would have derived.
    InvalidIdentity {
        /// The kind of identity the text was offered as.
        kind: &'static str,
        /// The text that was offered.
        text: String,
    },
    /// A procedure declared no steps at all.
    NoSteps,
    /// A procedure declared the same step name twice.
    DuplicateStep(String),
    /// A step declared the same hook name twice, in one stage or across both.
    DuplicateHook(String),
    /// A step declared the same child procedure twice.
    DuplicateChild(String),
    /// A step was named that the procedure does not declare.
    UndeclaredStep(String),
    /// A store behind the queue could not be read or written.
    Store(StoreError),
    /// A failed step's entry could not be queued, so the run is refused and the outcome is carried.
    ///
    /// This is the one refusal that holds a [`StepOutcome`]: the step ran, its evidence exists, and
    /// the failure could not reach the queue. Answering `Ok` would report a failure nobody will
    /// drain, and dropping the outcome would lose the record of what happened, so the refusal keeps
    /// it.
    BackflowUnrecorded {
        /// The outcome whose entry could not be queued.
        outcome: Box<StepOutcome>,
        /// What the store said.
        error: StoreError,
    },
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
            Self::InvalidName { .. } => "invalid_name",
            Self::InvalidToken { .. } => "invalid_token",
            Self::InvalidIdentity { .. } => "invalid_identity",
            Self::NoSteps => "no_steps",
            Self::DuplicateStep(_) => "duplicate_step",
            Self::DuplicateHook(_) => "duplicate_hook",
            Self::DuplicateChild(_) => "duplicate_child",
            Self::UndeclaredStep(_) => "undeclared_step",
            Self::Store(_) => "store_failure",
            Self::BackflowUnrecorded { .. } => "backflow_unrecorded",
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
            Self::InvalidName { kind, name } => write!(
                f,
                "the {kind} {name:?} is not a lowercase slug of at most {NAME_MAX_BYTES} bytes"
            ),
            Self::InvalidToken { field, token } => write!(
                f,
                "{field} {token:?} is not a non-empty printable ASCII token of at most \
                 {TOKEN_MAX_BYTES} bytes with no spaces"
            ),
            Self::InvalidIdentity { kind, text } => write!(
                f,
                "{text:?} is not a {kind} identity in the canonical form this crate derives"
            ),
            Self::NoSteps => f.write_str(
                "the procedure declares no steps; a declaration with nothing in it describes \
                 nothing that can run",
            ),
            Self::DuplicateStep(name) => {
                write!(f, "the step {name:?} is declared twice in one procedure")
            }
            Self::DuplicateHook(name) => write!(
                f,
                "the hook {name:?} is declared twice on one step; one hook, one place in the plan"
            ),
            Self::DuplicateChild(procedure) => write!(
                f,
                "the child procedure {procedure:?} is declared twice on one step"
            ),
            Self::UndeclaredStep(name) => write!(
                f,
                "the step {name:?} is not declared by this procedure; no step is implied"
            ),
            Self::Store(error) => write!(f, "the backflow queue could not be used: {error}"),
            Self::BackflowUnrecorded { outcome, error } => write!(
                f,
                "the step {} failed with {}, and the entry could not be queued: {error}",
                outcome.evidence().step(),
                outcome.evidence().code()
            ),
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
    let valid =
        token.len() <= TOKEN_MAX_BYTES && token.bytes().all(|byte| (0x21..=0x7e).contains(&byte));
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
