//! `reversal-plan` -- what undoing a recorded run would do, and what isolating a tenant would close.
//!
//! Two acts exist because a provisioning cycle and an incident both need an undo. The first is the
//! reversal of one recorded run: read the activity log, refuse a run a later run for the same tenant
//! superseded, recognise a run already reversed, and otherwise name the recorded steps in reverse
//! order. The second is emergency isolation: close every access path one tenant actually has, in a
//! declared order, and reopen them in the opposite order. Both produce a receipt.
//!
//! This crate decides and reports. It never reads a file, calls an adapter, writes a receipt or looks
//! at a clock: the caller parses the log, supplies the outcomes of the steps it ran, and appends the
//! bytes [`Receipt::render`] returns. See [Seams](#seams).
//!
//! # The two orders, which are meaning
//!
//! - **A reversal is the recorded order, reversed.** A step recorded twice appears twice and is
//!   reversed twice.
//! - **Isolation is the declared access-path order; resume is that order reversed.** The caller
//!   declares the list, so no deployment vocabulary lives in this crate.
//!
//! Neither list is sorted, collapsed or deduplicated, and both are rendered in the order they were
//! built. A plan is a sequence, not a set.
//!
//! # A plan is a preview
//!
//! ```
//! use reversal_plan::{Instant, Record, Runs, Stamp, StepOutcome, Vocabulary};
//!
//! # fn main() -> Result<(), reversal_plan::Refusal> {
//! let records = vec![
//!     Record::run_start("acme", "run-1", Stamp::at_seconds(100.0)?),
//!     Record::action("acme", "run-1", "provision.identity", Stamp::at_seconds(101.0)?),
//!     Record::action("acme", "run-1", "provision.database", Stamp::at_seconds(102.0)?),
//!     Record::run_end("acme", "run-1", Stamp::at_seconds(103.0)?),
//! ];
//! let runs = Runs::rebuild(&records, &Vocabulary::new('.', 1))?;
//!
//! // The plan is the preview, and it names the steps whether or not anyone applies it.
//! let plan = runs.plan_reversal("run-1")?;
//! assert_eq!(plan.would_reverse().join(","), "database,identity");
//!
//! // Applying it takes the outcome of each planned step, in that order.
//! let outcomes = [StepOutcome::Done, StepOutcome::Done];
//! let reversal = plan.reverse(&outcomes, "operator", Instant::ZERO, None)?;
//! assert!(reversal.is_complete());
//! assert!(reversal.receipt().render().contains("\"action\":\"rollback\""));
//! # Ok(())
//! # }
//! ```
//!
//! # The dry run previews the real steps
//!
//! A plan is the default and the only preview an operator gets, so [`Plan::would_reverse`] is
//! computed from the run itself, and [`Plan::reverse`] refuses an outcome list of any other length.
//! The list the preview shows is therefore the list the act is held to.
//!
//! The reference does not do this. `engine.py`, line 857 reads
//! `steps = list(reversed(run.actions)) if apply else []`, so a dry-run rollback of a ten-step run
//! answers `would_reverse: []` while claiming to be a preview. The test
//! `gotchas::gotcha_1_the_preview_shows_the_steps_the_act_will_use` pins the reference's rule beside
//! this one, and the guard's removal is the crate's RED case (see `docs/RED.md`).
//!
//! # Gotchas
//!
//! Each of these is a place the reference's behaviour was read off its source, and where possible
//! measured against a running copy, and each one says what this crate does instead.
//!
//! 1. **The dry run never showed what it would reverse** (engine.py, line 857, above). The plan
//!    names the steps always, and the preview is the same list the act uses. The reference's empty
//!    list is pinned beside it rather than reproduced.
//! 2. **Already reversed wins over superseded** (engine.py, lines 839-855: the reversed check is
//!    above the supersession check). Kept, and it is the order in [`Runs::plan_reversal`]. The
//!    answer is a [`Verdict`], not a refusal, because the reference answers it rather than raising:
//!    a run reversed and then superseded reports [`Verdict::AlreadyReversed`].
//! 3. **A partial reversal was marked reversed** (engine.py, line 899 runs the marker even when
//!    steps failed), so a retry reported `already_reversed` and never retried the failed steps.
//!    Changed: a partial reversal is [`Completeness::Partial`], [`Reversal::retry_plan`] plans
//!    exactly the steps that failed, and a rollback receipt whose result is `partial` is a
//!    [`Finding::PartialReversal`] rather than a reversal mark. [`Reversal::is_complete`] is the
//!    condition under which the caller should write the explicit marker.
//! 4. **The rollback-receipt branch was dead.** `runs_for` looks a run up by `run_id` (activity.py,
//!    line 229) but a rollback receipt carries the run id only as `activityRef` (engine.py, line
//!    893), so `rolled_back_at` stayed null (measured). Here a receipt is matched by its
//!    `activity_ref`, which is the branch's intent, and only an `ok` result marks a run - see
//!    gotcha 3 for why `partial` does not.
//! 5. **Reversal acts on recorded steps, which repeat or are absent.** Duplicates are kept in order:
//!    a step done twice is reversed twice. A run with no recorded steps plans an empty list,
//!    reverses nothing and is complete, with a receipt whose result is `ok`, as the reference's
//!    empty loop does.
//! 6. **An unknown tenant was planned as if it had every path.** The reference's stub marks all
//!    four paths `ok` (engine.py, lines 925-941) so an isolation during a store outage attempts
//!    everything, but it cannot tell a store outage from a tenant that does not exist (measured: a
//!    dry run for an unknown tenant plans every path). Changed: the caller says which world it is
//!    in - [`StoreView::Read`] with the tenant's path states, or [`StoreView::Unavailable`] with the
//!    declared list - and both the plan and the result carry [`ViewKind`], so the case is always
//!    reported. An unavailable view also carries a [`Finding::StoreUnavailable`].
//! 7. **Resume did not check that the tenant was isolated** (isolation.py, lines 132-147). Kept: a
//!    resume of an active tenant reopens its paths and records a receipt. The crate cannot know what
//!    an isolation did, and a refusal would need a store this crate does not have. The record is the
//!    check: a mistaken resume is visible in the receipt.
//! 8. **Action parsing dropped and invented steps** (activity.py, lines 246-248: no separator is
//!    dropped, `provision.` appends an empty name). Changed: [`Vocabulary::step`] refuses an empty
//!    token and names a missing separator, and both arrive as [`Finding::UnparseableAction`] on the
//!    plan rather than vanishing.
//! 9. **Malformed records raised.** A non-object line raises `AttributeError` in `runs_for`, and a
//!    string `at` raises `TypeError` when two starts are compared (activity.py, line 304). Changed: a
//!    line the caller cannot parse never reaches this crate - counting it stays with the caller, as
//!    `corrupt_lines` does (line 218) - and a record whose `at` is not a number refuses the rebuild
//!    with [`Refusal::UnreadableInstant`] naming the record's position. An unreadable instant cannot
//!    be ordered, and supersession is an ordering decision, so there is no default to fall back on.
//!    A caller that would rather drop such a record drops it before calling.
//! 10. **A duplicate `run_start` rewrote the run and listed it twice** (activity.py, lines 230-241;
//!     measured: two entries, both carrying the later start time and only the later actions).
//!     Changed: one run id is one run. The later start wins, the earlier steps are cleared as the
//!     reference clears them, and [`Finding::DuplicateStart`] records both instants and how many
//!     steps were dropped.
//! 11. **Receipts are validated against a retention registry** (activity.py, lines 53-56). Changed:
//!     [`Retention`] is optional caller data and is rendered only when supplied. The registry is the
//!     estate's vocabulary, so it is not here.
//!
//! # Two representation choices
//!
//! Neither changes what the reference does, and both are forced by a property of this crate:
//!
//! - **`failed` is a list of `{step, reason}` pairs, not a mapping.** The reference's `failed` is a
//!   dict keyed by step (engine.py, line 889), which can hold one reason per step name. A step
//!   recorded twice can fail twice ([gotcha 5](#gotchas)), so a mapping would silently keep the last
//!   one.
//! - **Receipts render through an in-crate writer.** The reference hands its receipt to a JSON
//!   library (activity.py, line 125). This crate has no runtime dependency, so the writer it needs
//!   is here: a declared key order, an escape for every character JSON requires one for, and
//!   nothing else.
//!
//! # Seams
//!
//! | what the reference does | what this crate takes |
//! |---|---|
//! | reads a JSONL file (activity.py, lines 196-215) | [`Record`] values, in file order |
//! | looks a run up and compares it with its siblings | [`Runs`], the rebuilt run set: a lone run cannot answer a supersession question |
//! | asks its store for the tenant (isolation.py, lines 103-118) | [`StoreView`], which says whether the read happened |
//! | calls one adapter per step | [`StepOutcome`] per planned step, positionally |
//! | writes the receipt and the marker | [`Receipt::render`], and the caller's own append |
//! | reads the clock (`time.time()`) | [`Instant`] supplied by the caller |
//!
//! No environment, no socket, no shell, no file, no randomness. The crate has no runtime dependencies
//! and forbids `unsafe`.
//!
//! # Determinism
//!
//! The same records and the same outcomes give the same plan, the same result and byte-identical
//! receipts:
//!
//! - runs are in the file order of their `run_start`, and the supersession scan is that order, so it
//!   names the first strictly later run rather than the latest (activity.py, lines 301-305);
//! - a reversal's steps are the recorded order reversed, duplicates included;
//! - an isolation's steps are the declared order, a resume's the reverse;
//! - nothing is stored in a map. Every scan is over a vector in the order it was given, and no
//!   rendered string is ever an identity or a tie-break;
//! - the first fault in a declared path list is the one refused, and that order is the caller's
//!   declaration, so the answer does not depend on which fault was found first by a hash.
//!
//! [`Receipt::render`] writes its keys in a fixed order, which is what makes two receipts from the
//! same inputs the same bytes.

#![deny(missing_docs)]

pub mod finding;
pub mod instant;
pub mod isolation;
pub mod receipt;
pub mod record;
pub mod refusal;
pub mod reversal;
pub mod run;

mod json;
mod outcome;

pub use finding::{ActionFault, Finding};
pub use instant::{Instant, Stamp};
pub use isolation::{
    Isolation, IsolationPlan, IsolationRequest, Operation, PathState, PathStatus, STORE,
    StoreOutcome, StoreView, ViewKind,
};
pub use outcome::{Completeness, StepOutcome};
pub use receipt::{Action, Detail, Failure, Outcome, Receipt, Retention};
pub use record::Record;
pub use refusal::Refusal;
pub use reversal::{Plan, Reversal, Verdict};
pub use run::{Mark, MarkBy, Run, Runs, Vocabulary};
