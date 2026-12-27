//! `landing-evidence` -- did the run produce work, and what lands it?
//!
//! A run that ends with nobody watching is not work; it is a process that exited. This crate is the
//! return path from a finished run to an artifact a reader can point at. It is deliberately only half
//! of that path: it reads a finished run as [observations](Observations), decides whether there is
//! anything to land, and returns the ordered [plan](Plan) that lands it. Something outside the crate
//! performs the steps.
//!
//! # The shape: observations in, a plan of steps out
//!
//! Two calls do the work:
//!
//! | call | answer |
//! |---|---|
//! | [`observe`] | one [`Observations`] value, read through three caller-supplied seams |
//! | [`plan_landing`] / [`plan_checkpoint`] | one [`Plan`]: a fixed list of [`Step`]s, in order |
//!
//! The seams are the whole of what this crate may know about the world:
//!
//! - [`WorktreeInspector`] -- the branch, the dirty paths, the staged paths, how many commits are
//!   ahead of base, and the commit log.
//! - [`ForgeView`] -- whether a branch exists, and whether an open pull request already has a head.
//! - [`LedgerView`] -- the story's subject, and the comments already on it.
//!
//! Nothing else is asked of anybody. The crate never runs a version-control tool, never calls a
//! forge or a ledger, and never opens a file: [`plan_landing`] is arithmetic over a value, which is
//! why the same observations give the same plan on any machine and under emulation.
//!
//! An **executor** lives outside the crate and does what a plan says, one step at a time, reporting
//! each step back through [`Trail::advance`]. The trail is what turns a plan plus its reports into an
//! [`Outcome`], and it is where the ordering rule is enforced: a step can only be reported after the
//! one before it, and after a step whose failure stops the landing nothing further can be reported at
//! all. That is how "a push failure stops before the pull request, the comment and the closure" is a
//! property of the type rather than a rule an executor has to remember.
//!
//! # A clean tree is an outcome, not a failure
//!
//! A run whose tree is clean and whose branch holds no commits ahead of base produced nothing, and
//! that is a legal end to a run. It is [`Outcome::NoChange`]: the session closes `done` with the
//! closure reason `completed` and the closure target `no-change`, and the story does not move.
//!
//! The reason and the target are separate fields on [`Closure`] and separate types
//! ([`ClosureReason`], [`ClosureTarget`]) on purpose. A ledger's closure reason is an enum, and
//! `no-change` is not a member of it: sending it fails the write, the session stays `running`, and the
//! run reports that it closed. So `no-change` is the *target* of the closure and `completed` is its
//! *reason*, and the two cannot be swapped by a caller who mistypes a string.
//!
//! # The evidence of work
//!
//! **Commits ahead of base are the evidence of work.** A branch existing is not evidence, because
//! provisioning creates branches, so a branch with nothing on it is a run that did nothing. The
//! base is the caller's choice when it names one, otherwise the repository's preferred branch when it
//! exists, otherwise the fallback branch.
//!
//! # What a landing ends in
//!
//! Every landing ends in exactly one of these, and [`Outcome::label`] names it:
//!
//! | outcome | what happened |
//! |---|---|
//! | `planned` | nothing has been reported yet |
//! | `in-progress` | some steps done, none failed, not all reported: a partial landing a re-run finishes |
//! | `no-change` | nothing to land; the session closed done, target no-change |
//! | `handed-off` | complete: pushed, pull request in hand, receipt posted, session closed handed-off, story in review |
//! | `handed-off-without-pull-request` | the same, and no pull request was in hand |
//! | `handed-off-without-receipt` | the same, and no receipt was posted |
//! | `handed-off-without-pull-request-or-receipt` | both of the above |
//! | `handed-off-with-unknown-receipt` | the comment list could not be read, so whether a receipt exists is unknown |
//! | `handed-off-unconfirmed` | neither piece of evidence could be established |
//! | `checkpointed` | a checkpoint committed and pushed, with the short sha it recorded |
//! | `nothing-to-checkpoint` | a checkpoint found nothing of its own to record |
//! | `stopped` | a step whose failure stops the landing failed: nothing after it happened |
//! | `close-refused` | the closure write was refused: the session is still running and the story did not move |
//!
//! **A landing without a pull request is not a completed hand-off**, and it does not get to look like
//! one. The reference opens a pull request, and if that open fails it keeps going: it comments, it
//! closes the session as handed off, and it reports `landed` true. Reporting that as a completed
//! hand-off is a lie an operator only discovers in review, so this crate keeps both facts: the
//! landing did happen ([`Outcome::landed`] is true, the session is closed, the branch is pushed), and
//! the hand-off is short of a completed one ([`Outcome::is_complete_handoff`] is false, the pull
//! request evidence is `absent`, and the deviation is named). The same three-valued evidence is
//! applied to the receipt, because a comment list this crate could not read is `unknown`, never
//! `absent`: posting a receipt that might already be there is how one run leaves two.
//!
//! # Idempotency
//!
//! A re-run after a partial landing must not duplicate anything, and the argument is a table, not a
//! hope. Each step is either idempotent on its own or planned away by an observation:
//!
//! | step | why a re-run does not duplicate it |
//! |---|---|
//! | commit | a commit is made only when something is staged, which is an observation; a body that already committed leaves nothing staged, so the step is [`Step::CommitEmpty`] and nothing is created |
//! | push | a push of a branch that already carries those commits moves nothing |
//! | pull request | an open pull request with this head is read through [`ForgeView::open_pull_request`] and reused ([`Step::ReusePullRequest`]) rather than opened again |
//! | receipt comment | a comment containing the receipt marker is read through [`LedgerView::comments`] and the step becomes [`Step::ReceiptCommentExists`] |
//! | closure | a session that is already terminal is closed again with the same state and reason, which leaves it where it was |
//!
//! `tests/idempotency.rs` is the executable form of that table: it plans a landing, applies the plan
//! to the fake views, plans again, and shows the second plan holding no commit, no pull request and no
//! comment.
//!
//! # Runtime artifacts, and the one list that is not the only list
//!
//! A finished worktree is dirty with things that are not work: the context file a run was given,
//! run-scoped state, log files, a bytecode cache, compiled bytecode, the test cache. A landing stages
//! everything and then **unstages** those, rather than excluding them from the staging pathspec,
//! because naming an ignored path in an add pathspec makes the version-control tool refuse the whole
//! add -- one ignored path would cost the entire commit. Staging first and unstaging after cannot
//! refuse.
//!
//! The list is [caller-supplied](ArtifactRules) with a documented default, and there are three lists
//! in the wider system, not one:
//!
//! | list | what it holds |
//! |---|---|
//! | [`ArtifactRules::default`] (landing) | the context file, run-scoped names, `*.log`, bytecode caches, `*.pyc`, the test cache |
//! | [`ArtifactRules::checkpoint_default`] (checkpoint) | the context file and log files only |
//! | the review gate's own list | the context file, run-scoped logs, and the on-disk state directory of a forge client |
//!
//! They differ on purpose, and the differences are worth stating because a reader will otherwise
//! assume one list governs all three:
//!
//! - **Checkpoint is narrower.** A checkpoint exists to make a timeout cost a turn and not the edits,
//!   so it records as much as it can and leaves the tree as it found it; the reference's checkpoint
//!   pathspec excludes the context file and run logs and nothing else, which means a checkpoint will
//!   commit a bytecode cache. This crate's checkpoint default keeps that behaviour and adds `*.log`
//!   generally, because a log file is never an edit. A deployment that wants the landing list at
//!   checkpoint time passes [`ArtifactRules::default`] there.
//! - **The review gate is wider by one entry.** It also drops a forge client's on-disk state
//!   directory, which a landing never has to: that directory is not published by a push. Naming it in
//!   this crate would put a product name in a public crate, so a deployment whose worktree has one
//!   adds it through [`ArtifactRules::with_directories`], and the review gate needs it because it
//!   reads a diff the client produced rather than a commit this crate shaped.
//! - **Both of this crate's lists match a name in any directory.** The reference matches the context
//!   file and the run-name prefix only at the root of the tree and the test cache only as a root
//!   directory; a context file three directories down is the same runtime state as one at the root,
//!   and the review gate's own pattern already matches at any depth.
//!
//! # Decisions where the reference was wrong, silent, or unsafe to copy
//!
//! Each of these is a named deviation, and each one is visible in the plan or the outcome rather than
//! being a quiet difference a reader has to find in the diff.
//!
//! 1. **Secrets and wiring stay out of the crate.** Credential reads, tokens, privilege escalation,
//!    forge and ledger endpoints, network addresses and the credential helper are the executor's.
//!    This crate takes observations and returns a plan, so there is nothing to leak and no adapter to
//!    stub: the trait implementations are where a deployment puts them.
//! 2. **A failed pull-request open still lands, and is not a completed hand-off.** See [the states
//!    above](#what-a-landing-ends-in): `landed` true, `is_complete_handoff` false,
//!    [`Deviation::PullRequestAbsent`] named.
//! 3. **A tree holding only runtime artifacts is no-change when nothing is ahead.** The reference
//!    records `commit-empty` rather than `clean-tree` for such a tree, so with zero commits ahead it
//!    does not take its no-change path: it pushes and opens a pull request whose only content is
//!    runtime state. This crate decides the other way. Artifacts are not work, the evidence of work
//!    is commits ahead of base, and a pull request containing a run's log is not a reviewable
//!    artifact. So a tree whose only changes are artifacts, with nothing ahead, is
//!    [`Outcome::NoChange`] -- and because it is a change from the reference, the plan says so with
//!    [`Deviation::RuntimeOnlyIsNoChange`] and still lists the staging and unstaging steps it would
//!    have taken, so a reader can see the tree was not clean.
//! 4. **An unreadable comment list is unknown, not absent.** The reference posts the receipt when its
//!    comment read fails, which is how one landing leaves two receipts on one story. Here a comment
//!    list that could not be read yields [`Step::SkipReceiptComment`] with
//!    [`SkipReason::ReceiptUnknown`], the receipt evidence is `unknown`, the landing is
//!    `handed-off-with-unknown-receipt`, and the step carries the read failure's detail. Nothing is
//!    posted that might be a duplicate; an operator posts it once, by hand, after looking.
//! 5. **A story that cannot be found skips the receipt and still closes.** The reference records
//!    `comment-no-task` and carries on to the closure, and so does this crate: the skip is a step with
//!    [`SkipReason::NoStory`] (or [`SkipReason::StoryUnreadable`] when the lookup failed rather than
//!    finding nothing), and the outcome is `handed-off-without-receipt` with
//!    [`Deviation::ReceiptAbsent`]. The work still lands; only the receipt is missing, and it is named.
//! 6. **`requeue` is not here.** Sending a story back to the same body for another turn is a
//!    transition of the session state machine, and the state machine owns it. This crate plans a
//!    landing, and a requeue is not a landing: it ends no session, it moves no work forward, and a
//!    second implementation of it would be a second idea of what a session may do next.
//! 7. **The artifact lists are data, and there are three of them.** See [the section
//!    above](#runtime-artifacts-and-the-one-list-that-is-not-the-only-list).
//!
//! Three smaller ones:
//!
//! - The reference truncates the commit subject at 200 characters and the pull request title at 120.
//!   Both limits are kept.
//! - The reference fetches the commit log and passes it to the receipt comment, where it is never
//!   rendered. The log is kept on the plan -- it is the evidence a reviewer checks -- and it is not
//!   put in the receipt text.
//! - The reference renders its receipt after it has opened the pull request, so the receipt names the
//!   address. A plan is made before the address exists, so the receipt of a landing that opens its own
//!   pull request names the branch and the commit count and not the address. The address still reaches
//!   the story: [`Closure::external_ref`] is [`ExternalRef::FromPullRequestStep`], and the closure is
//!   the field a ledger records. A plan that reuses an open pull request already holds the address, so
//!   its receipt names it.
//!
//! # What is not ported
//!
//! The credential read, the version-control invocations, the push with its credential helper, the
//! forge and ledger HTTP calls, the notification on a failed closure, and `requeue`. Those are the
//! deployment: what is left is the decision and the order of the steps, which is what a test can hold
//! still.
//!
//! # Determinism
//!
//! The plan is a fixed list in a stated order, and nothing in it is ordered by a hash, by insertion,
//! or by a clock. Path lists are sorted and deduplicated when they are observed; deviations are
//! ordered by their own rank rather than by the order the planner noticed them; and no field is
//! identified by its rendering -- a step compares by its fields, so an absent optional field and a
//! field holding the empty string are different steps, which they would not be if a rendered line
//! were the identity. The commit log is the one list kept in the order the inspector returned it,
//! because that order is the history itself.
//!
//! # No ambient authority
//!
//! No environment variable, no socket, no file, no process, no clock, no randomness, no dependency.
//! Everything this crate knows arrives as an argument or through a trait, which is what lets the same
//! tests run unchanged on x86_64 and under emulated aarch64.
//!
//! # Refusals
//!
//! Every refusal carries a stable [`Refusal::code`].
//!
//! | code | what happened |
//! |---|---|
//! | `malformed_tag` | a story or identity tag that is empty, too long, or not printable ASCII without spaces |
//! | `malformed_template` | a template with an unclosed slot, a closing brace that closes nothing, or a byte that is not printable ASCII |
//! | `unknown_slot` | a template naming a slot this crate does not fill |
//! | `unreadable` | an observation could not be read: the plan is not made rather than guessed |
//! | `halted` | a step was reported after a step whose failure stops the landing |
//! | `trail_complete` | a step was reported after the last one in the plan |
//!
//! # Example
//!
//! ```
//! use std::cell::RefCell;
//! use std::rc::Rc;
//!
//! use landing_evidence::{
//!     ForgeView, LandingRequest, LedgerView, Policy, ReadError, Tag, WorktreeInspector, observe,
//!     plan_landing,
//! };
//!
//! /// One finished run, as the three seams would report it.
//! #[derive(Default)]
//! struct Run {
//!     dirty: Vec<String>,
//!     ahead: u32,
//! }
//!
//! struct Worktree(Rc<RefCell<Run>>);
//! struct Forge(Rc<RefCell<Run>>);
//! struct Ledger(Rc<RefCell<Run>>);
//!
//! impl WorktreeInspector for Worktree {
//!     fn branch(&mut self) -> Result<String, ReadError> {
//!         Ok("story/48-x".to_owned())
//!     }
//!     fn dirty_paths(&mut self) -> Result<Vec<String>, ReadError> {
//!         Ok(self.0.borrow().dirty.clone())
//!     }
//!     fn staged_paths(&mut self) -> Result<Vec<String>, ReadError> {
//!         Ok(Vec::new())
//!     }
//!     fn commits_ahead(&mut self, _base: &str) -> Result<u32, ReadError> {
//!         Ok(self.0.borrow().ahead)
//!     }
//!     fn commit_log(&mut self, _base: &str) -> Result<Vec<String>, ReadError> {
//!         Ok(vec!["48: the commit the branch is ahead by".to_owned()])
//!     }
//! }
//!
//! impl ForgeView for Forge {
//!     fn branch_exists(&mut self, branch: &str) -> Result<bool, ReadError> {
//!         Ok(branch == "working")
//!     }
//!     fn open_pull_request(&mut self, _head: &str) -> Result<Option<String>, ReadError> {
//!         Ok(None)
//!     }
//! }
//!
//! impl LedgerView for Ledger {
//!     fn story_subject(&mut self, _story: &Tag) -> Result<Option<String>, ReadError> {
//!         Ok(Some("landing evidence".to_owned()))
//!     }
//!     fn comments(&mut self, _story: &Tag) -> Result<Vec<String>, ReadError> {
//!         Ok(Vec::new())
//!     }
//! }
//!
//! fn main() -> Result<(), landing_evidence::Refusal> {
//!     let run = Rc::new(RefCell::new(Run { dirty: vec![".agent-run-1.log".to_owned()], ahead: 0 }));
//!     let request = LandingRequest::new(Tag::parse("48")?, Tag::parse("worker")?);
//!     let policy = Policy::default();
//!     let observations = observe(
//!         &request,
//!         &mut Worktree(Rc::clone(&run)),
//!         &mut Forge(Rc::clone(&run)),
//!         &mut Ledger(Rc::clone(&run)),
//!         &policy,
//!     )?;
//!     let plan = plan_landing(&request, &observations, &policy);
//!     // Nothing but a run log, and nothing ahead: a clean tree would have been the same answer.
//!     assert_eq!(plan.kind(), landing_evidence::PlanKind::NoChange);
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod artifacts;
pub mod observation;
pub mod plan;
pub mod template;
pub mod trail;

pub use artifacts::ArtifactRules;
pub use observation::{
    CommentList, ForgeView, LedgerView, Observations, PullRequestLookup, ReadError, StoryLookup,
    WorktreeInspector, observe,
};
pub use plan::{
    Changes, Closure, ClosureReason, ClosureTarget, ExternalRef, LandingRequest, Plan, PlanKind,
    SessionState, SkipReason, Step, plan_checkpoint, plan_landing,
};
pub use template::{BaseCandidates, LandingStyle, Policy, Template};
pub use trail::{Deviation, Evidence, OnFailure, Outcome, Stage, StepResult, StepStatus, Trail};

/// The longest story or identity tag this crate accepts, in bytes.
pub const MAX_TAG_BYTES: usize = 64;

/// The most characters of a commit subject this crate keeps.
pub const COMMIT_SUBJECT_MAX_CHARS: usize = 200;

/// The most characters of a pull request title this crate keeps.
pub const TITLE_MAX_CHARS: usize = 120;

/// A story identifier or a working identity.
///
/// Validated once, at the boundary, so that a tag can be rendered into a commit message, a receipt
/// marker and a closure without a caller wondering whether it will break one of them: not empty, not
/// whitespace, no control character, no non-ASCII byte, no unbounded length. Compared byte for byte
/// and never normalised, because two stories that differ by a case are two stories.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tag(String);

impl Tag {
    /// Read a tag, refusing anything that is not one.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedTag`] naming the problem: empty, longer than [`MAX_TAG_BYTES`] bytes, a
    /// character that is not printable ASCII, or any whitespace.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let problem = if text.is_empty() {
            Some("the tag is empty")
        } else if text.len() > MAX_TAG_BYTES {
            Some("the tag is longer than 64 bytes")
        } else if !text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
            Some("the tag holds whitespace, a control character or a non-ASCII byte")
        } else {
            None
        };
        match problem {
            Some(problem) => Err(Refusal::MalformedTag {
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self(text.to_owned())),
        }
    }

    /// The tag as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why an observation, a template, a tag or a report was refused.
///
/// A refusal means no plan was made on account of it: [`observe`] refuses before anything is decided,
/// so a refused observation has decided nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A story or identity tag was not a tag.
    MalformedTag {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A template was not a template.
    MalformedTemplate {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A template named a slot this crate does not fill.
    UnknownSlot {
        /// The slot as the template spelled it.
        found: String,
        /// The slots that exist.
        known: &'static [&'static str],
    },
    /// An observation could not be read, so nothing was decided from it.
    Unreadable {
        /// Which observation, in this crate's own vocabulary.
        what: &'static str,
        /// What the seam said.
        detail: String,
    },
    /// A step was reported after a step whose failure stops the landing.
    Halted {
        /// The step that stopped it.
        at: Stage,
    },
    /// A step was reported after the last step in the plan.
    TrailComplete,
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MalformedTag { .. } => "malformed_tag",
            Self::MalformedTemplate { .. } => "malformed_template",
            Self::UnknownSlot { .. } => "unknown_slot",
            Self::Unreadable { .. } => "unreadable",
            Self::Halted { .. } => "halted",
            Self::TrailComplete => "trail_complete",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedTag { found, problem } => {
                write!(f, "tag {found:?} is not a tag: {problem}")
            }
            Self::MalformedTemplate { found, problem } => {
                write!(f, "template {found:?} is not a template: {problem}")
            }
            Self::UnknownSlot { found, known } => write!(
                f,
                "template slot {{{found}}} is not one this crate fills; the slots are {}",
                known.join(", ")
            ),
            Self::Unreadable { what, detail } => {
                write!(f, "{what} could not be read: {detail}")
            }
            Self::Halted { at } => write!(
                f,
                "the landing stopped at {at}, so nothing after it can be reported"
            ),
            Self::TrailComplete => f.write_str("every step in the plan has already been reported"),
        }
    }
}

impl std::error::Error for Refusal {}
