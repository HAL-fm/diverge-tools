//! Observations turned into a plan: the steps, in the order they happen.
//!
//! Planning is pure. [`plan_landing`] and [`plan_checkpoint`] take a request, an [`Observations`]
//! value and a [`Policy`], and return a [`Plan`]: a fixed list of [`Step`]s plus the deviations that
//! make this plan different from a plain landing. Nothing is read, nothing is written, and nothing is
//! decided by a clock, so two calls with the same arguments return equal plans.
//!
//! # The order, and why it is this order
//!
//! | step | when it is planned |
//! |---|---|
//! | [`Step::CleanTree`] | the tree has no changes at all |
//! | [`Step::StageEverything`] | the tree is dirty: stage it all, because naming an ignored path in an add pathspec refuses the whole add |
//! | [`Step::UnstageRuntimeArtifacts`] | the dirty paths include runtime state, which is never committed |
//! | [`Step::Commit`] | work remains staged after the unstaging |
//! | [`Step::CommitEmpty`] | nothing remains staged: the body already committed its own work |
//! | [`Step::Push`] | there is something to push |
//! | [`Step::ReusePullRequest`] / [`Step::OpenPullRequest`] | a pull request for this head, found or made |
//! | [`Step::PostReceiptComment`] / [`Step::ReceiptCommentExists`] / [`Step::SkipReceiptComment`] | the receipt, unless one is already there or the story is not |
//! | [`Step::CloseSession`] | the session ends: handed off, or done with nothing to land |
//! | [`Step::MoveStoryToReview`] | the story exists and the work was handed off |
//!
//! A checkpoint has its own shorter order: stage, unstage, commit, record the short sha on the
//! session, push.
//!
//! # What is decided, and from what
//!
//! **Commits ahead of base are the evidence of work**, so the decision to land is
//! `commits_ahead > 0`, once the runtime artifacts are taken out of the tree. A clean tree with
//! nothing ahead is [`PlanKind::NoChange`]; a tree whose only changes are runtime artifacts, with
//! nothing ahead, is [`PlanKind::NoChange`] too, and the plan says so with
//! [`Deviation::RuntimeOnlyIsNoChange`]. A branch existing is never evidence, because provisioning
//! creates branches.

use std::fmt;

use crate::observation::{CommentList, Observations, PullRequestLookup, StoryLookup};
use crate::trail::{Deviation, OnFailure, Stage};
use crate::{ArtifactRules, Policy, Tag};

/// A short string cut to a character count, never in the middle of a character.
pub(crate) fn truncate_chars(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((index, _)) => text[..index].to_owned(),
        None => text.to_owned(),
    }
}

/// What a landing or a checkpoint is being asked for.
///
/// The story and the identity are the caller's; the branch, the base and everything else is observed.
/// A base is the caller's decision when it names one, and a resolution from [`Policy::base`] when it
/// does not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandingRequest {
    story: Tag,
    identity: Tag,
    base: Option<String>,
}

impl LandingRequest {
    /// A landing of `story`'s work, as `identity`.
    #[must_use]
    pub fn new(story: Tag, identity: Tag) -> Self {
        Self {
            story,
            identity,
            base: None,
        }
    }

    /// Land onto this base rather than resolving one, which is what a caller with its own promotion
    /// line does.
    #[must_use]
    pub fn with_base(mut self, base: impl Into<String>) -> Self {
        self.base = Some(base.into());
        self
    }

    /// The story.
    #[must_use]
    pub fn story(&self) -> &Tag {
        &self.story
    }

    /// The working identity.
    #[must_use]
    pub fn identity(&self) -> &Tag {
        &self.identity
    }

    /// The base the caller named, if it named one.
    #[must_use]
    pub fn base(&self) -> Option<&str> {
        self.base.as_deref()
    }
}

/// The state a closed session ends in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SessionState {
    /// The session finished and there was nothing to do.
    Done,
    /// The session finished and handed its work to review.
    HandedOff,
}

impl SessionState {
    /// The state's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::HandedOff => "handed-off",
        }
    }
}

/// Why the session closed.
///
/// An enum because a ledger's closure reason is an enum, and a reason it does not know fails the write
/// while the session stays open. `no-change` is not a member: it is what happened, not why the session
/// ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClosureReason {
    /// The work was completed and there was nothing to land.
    Completed,
    /// The work was handed off for review.
    HandedOff,
}

impl ClosureReason {
    /// The reason's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::HandedOff => "handed-off",
        }
    }
}

/// Where the closure points.
///
/// Separate from [`ClosureReason`] on purpose: "the work is finished and there was nothing to do" is a
/// target, and `completed` is the reason that target is legal to record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClosureTarget {
    /// Nothing changed, so there is nothing to review.
    NoChange,
    /// The work went to review.
    Review,
}

impl ClosureTarget {
    /// The target's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoChange => "no-change",
            Self::Review => "review",
        }
    }
}

/// The external reference a closure carries.
///
/// Three cases, and the third is why this is not an `Option<String>`: "the reference is whatever the
/// pull request step produced" is not the same fact as "there is no reference", and an executor that
/// rendered both as the same empty string would record a hand-off without a pull request as if it had
/// one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExternalRef {
    /// The address the plan already holds.
    Known(String),
    /// Whatever the pull request step reported when it ran.
    FromPullRequestStep,
    /// No external reference at all.
    Absent,
}

/// One closure write: the session's terminal state, why, and where it points.
///
/// Four fields and four distinct types, because the reference's one call carried a state, a reason, a
/// target and an optional reference in one payload -- and sent `no-change` as the reason, which its own
/// ledger refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Closure {
    /// The state the session ends in.
    pub state: SessionState,
    /// Why it ended.
    pub reason: ClosureReason,
    /// What it points at.
    pub target: ClosureTarget,
    /// The reference the closure carries.
    pub external_ref: ExternalRef,
}

impl Closure {
    /// The closure of a run that produced nothing: done, completed, no-change, no reference.
    #[must_use]
    pub fn no_change() -> Self {
        Self {
            state: SessionState::Done,
            reason: ClosureReason::Completed,
            target: ClosureTarget::NoChange,
            external_ref: ExternalRef::Absent,
        }
    }

    /// The closure of a run that handed work off: handed-off, handed-off, review, and the reference.
    #[must_use]
    pub fn handed_off(external_ref: ExternalRef) -> Self {
        Self {
            state: SessionState::HandedOff,
            reason: ClosureReason::HandedOff,
            target: ClosureTarget::Review,
            external_ref,
        }
    }
}

impl fmt::Display for Closure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "state {} reason {} target {} external-ref {}",
            self.state.as_str(),
            self.reason.as_str(),
            self.target.as_str(),
            match &self.external_ref {
                ExternalRef::Known(address) => address.as_str(),
                ExternalRef::FromPullRequestStep => "from the pull request step",
                ExternalRef::Absent => "none",
            }
        )
    }
}

/// Why a receipt comment is not being posted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkipReason {
    /// The ledger answered and the story is not there.
    NoStory,
    /// The story lookup failed, which is not the same as a story that is not there.
    StoryUnreadable,
    /// The comment list could not be read, so a receipt might already be on the story.
    ReceiptUnknown,
}

impl SkipReason {
    /// The reason's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoStory => "no-story",
            Self::StoryUnreadable => "story-unreadable",
            Self::ReceiptUnknown => "receipt-unknown",
        }
    }
}

/// One step an executor performs, or deliberately does not.
///
/// Every step carries everything it needs, so an executor never has to look anything up: the paths to
/// unstage, the message to commit with, the title to open with, the body to post. A step is compared
/// by its fields, never by its rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The tree had no changes at all.
    CleanTree,
    /// Stage every change in the tree.
    ///
    /// Everything, not a list: naming an ignored path in an add pathspec makes the version-control
    /// tool refuse the whole add, so the runtime artifacts are taken back out afterwards instead.
    StageEverything,
    /// Take these paths back out of the index. They stay in the tree, uncommitted.
    UnstageRuntimeArtifacts {
        /// The paths, sorted.
        paths: Vec<String>,
    },
    /// Commit what is staged.
    Commit {
        /// The message, already rendered and already truncated.
        message: String,
        /// The paths the commit is expected to hold, sorted. Evidence for the operator; the commit
        /// itself takes whatever is staged.
        paths: Vec<String>,
    },
    /// Nothing remained staged, so no commit is made. Recorded rather than failed: a body that
    /// committed its own work leaves exactly this state, and it is a good one.
    CommitEmpty,
    /// Push the branch to the forge.
    Push {
        /// The branch, as the worktree spells it.
        branch: String,
    },
    /// Use the pull request that is already open for this head.
    ReusePullRequest {
        /// Its address.
        reference: String,
    },
    /// Open a pull request for this head.
    ///
    /// A step whose failure does not stop the landing: the reference comments and closes anyway, so
    /// the plan must say what happens if this fails rather than pretend the landing is complete.
    OpenPullRequest {
        /// The branch the pull request comes from.
        head: String,
        /// The branch it goes into.
        base: String,
        /// The title, already rendered and already truncated.
        title: String,
        /// The body, already rendered.
        body: String,
    },
    /// Post the receipt on the story.
    PostReceiptComment {
        /// The marker that makes a re-run recognise this receipt.
        marker: String,
        /// The body, already rendered.
        body: String,
    },
    /// A comment carrying the marker is already on the story, so nothing is posted.
    ReceiptCommentExists {
        /// The marker that was found.
        marker: String,
    },
    /// The receipt is not posted at all, for the stated reason.
    SkipReceiptComment {
        /// Why.
        reason: SkipReason,
        /// What the seam said, or what the ledger answered. Never empty.
        detail: String,
    },
    /// Close the session.
    CloseSession {
        /// The closure write.
        closure: Closure,
    },
    /// Move the story to review.
    MoveStoryToReview,
    /// Record the short sha of the checkpoint commit on the session.
    RecordCheckpoint {
        /// The story the session belongs to.
        story: Tag,
    },
}

impl Step {
    /// Which stage of a landing this step belongs to.
    #[must_use]
    pub const fn kind(&self) -> Stage {
        match self {
            Self::CleanTree
            | Self::StageEverything
            | Self::UnstageRuntimeArtifacts { .. }
            | Self::Commit { .. }
            | Self::CommitEmpty => Stage::Worktree,
            Self::Push { .. } => Stage::Push,
            Self::ReusePullRequest { .. } | Self::OpenPullRequest { .. } => Stage::PullRequest,
            Self::PostReceiptComment { .. }
            | Self::ReceiptCommentExists { .. }
            | Self::SkipReceiptComment { .. } => Stage::Receipt,
            Self::CloseSession { .. } => Stage::Close,
            Self::MoveStoryToReview => Stage::StoryMove,
            Self::RecordCheckpoint { .. } => Stage::Record,
        }
    }

    /// What happens to the landing when this step fails.
    ///
    /// | step | a failure means |
    /// |---|---|
    /// | stage, unstage, commit | the worktree refused: stop, because nothing after it would be honest |
    /// | push | the branch is not on the forge: stop, before the pull request, the receipt and the closure |
    /// | open pull request | land anyway, and report a hand-off that is short of a pull request |
    /// | receipt comment | land anyway, and report a hand-off that is short of a receipt |
    /// | close session | the session is still running: stop, and do not move the story |
    /// | move story to review | the session is closed: report it, and keep the landing |
    /// | record checkpoint | push anyway: durability on the session is a convenience, the commit is the fact |
    #[must_use]
    pub const fn on_failure(&self) -> OnFailure {
        match self {
            Self::CleanTree
            | Self::StageEverything
            | Self::UnstageRuntimeArtifacts { .. }
            | Self::Commit { .. }
            | Self::CommitEmpty
            | Self::Push { .. }
            | Self::CloseSession { .. } => OnFailure::Stop,
            Self::ReusePullRequest { .. }
            | Self::OpenPullRequest { .. }
            | Self::PostReceiptComment { .. }
            | Self::ReceiptCommentExists { .. }
            | Self::SkipReceiptComment { .. }
            | Self::MoveStoryToReview
            | Self::RecordCheckpoint { .. } => OnFailure::Continue,
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CleanTree => f.write_str("clean-tree"),
            Self::StageEverything => f.write_str("stage everything"),
            Self::UnstageRuntimeArtifacts { paths } => {
                write!(f, "unstage runtime artifacts ({})", paths.join(", "))
            }
            Self::Commit { message, paths } => {
                write!(f, "commit {message:?} ({} paths)", paths.len())
            }
            Self::CommitEmpty => f.write_str("commit-empty"),
            Self::Push { branch } => write!(f, "push {branch}"),
            Self::ReusePullRequest { reference } => write!(f, "reuse pull request {reference}"),
            Self::OpenPullRequest { head, base, .. } => {
                write!(f, "open pull request {head} -> {base}")
            }
            Self::PostReceiptComment { marker, .. } => write!(f, "post receipt {marker}"),
            Self::ReceiptCommentExists { marker } => write!(f, "receipt exists {marker}"),
            Self::SkipReceiptComment { reason, detail } => {
                write!(f, "skip receipt ({}): {detail}", reason.as_str())
            }
            Self::CloseSession { closure } => write!(f, "close session ({closure})"),
            Self::MoveStoryToReview => f.write_str("move story to review"),
            Self::RecordCheckpoint { story } => write!(f, "record checkpoint on {story}"),
        }
    }
}

/// Which kind of plan this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlanKind {
    /// Work will be landed: pushed, reviewed, receipted.
    Landing,
    /// Nothing to land; the session closes done.
    NoChange,
    /// A turn ended early and its tree is recorded and pushed.
    Checkpoint,
}

impl PlanKind {
    /// The kind's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Landing => "landing",
            Self::NoChange => "no-change",
            Self::Checkpoint => "checkpoint",
        }
    }
}

/// The tree, split into work and runtime state.
///
/// The split is the whole judgement a landing makes about a worktree, so it is a value a caller can
/// read rather than a number inside the planner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    clean: bool,
    real: Vec<String>,
    artifacts: Vec<String>,
}

impl Changes {
    /// Split a dirty tree into the paths that are work and the paths that are runtime state.
    ///
    /// Staged paths are part of the same question: a path already staged is a change the tree holds,
    /// and it is classified by the same rules.
    #[must_use]
    pub fn classify(dirty: &[String], staging: &[String], rules: &ArtifactRules) -> Self {
        let mut artifacts: Vec<String> = Vec::new();
        let mut real: Vec<String> = Vec::new();
        for path in dirty.iter().chain(staging.iter()) {
            if rules.is_artifact(path) {
                artifacts.push(path.clone());
            } else {
                real.push(path.clone());
            }
        }
        artifacts.sort();
        artifacts.dedup();
        real.sort();
        real.dedup();
        Self {
            clean: dirty.is_empty() && staging.is_empty(),
            real,
            artifacts,
        }
    }

    /// Whether the tree had no changes at all.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.clean
    }

    /// The paths that are work, sorted.
    #[must_use]
    pub fn real(&self) -> &[String] {
        &self.real
    }

    /// The paths that are runtime state, sorted.
    #[must_use]
    pub fn artifacts(&self) -> &[String] {
        &self.artifacts
    }
}

impl fmt::Display for Changes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.clean {
            return f.write_str("clean");
        }
        write!(
            f,
            "{} real, {} runtime artifacts",
            self.real.len(),
            self.artifacts.len()
        )
    }
}

/// The ordered steps that land one finished run, with everything the decision was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    kind: PlanKind,
    story: Tag,
    identity: Tag,
    subject: Option<String>,
    branch: String,
    base: String,
    base_confirmed: bool,
    commits_ahead: u32,
    expected_commits: u32,
    commit_log: Vec<String>,
    changes: Changes,
    steps: Vec<Step>,
    deviations: Vec<Deviation>,
}

impl Plan {
    /// The plan's one ordered list of steps.
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// What kind of plan this is.
    #[must_use]
    pub fn kind(&self) -> PlanKind {
        self.kind
    }

    /// The story.
    #[must_use]
    pub fn story(&self) -> &Tag {
        &self.story
    }

    /// The working identity.
    #[must_use]
    pub fn identity(&self) -> &Tag {
        &self.identity
    }

    /// The story's subject, when the ledger had one.
    #[must_use]
    pub fn subject(&self) -> Option<&str> {
        self.subject.as_deref()
    }

    /// The branch the plan lands.
    #[must_use]
    pub fn branch(&self) -> &str {
        &self.branch
    }

    /// The base the evidence was measured against.
    #[must_use]
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Whether the base was confirmed to exist.
    #[must_use]
    pub fn base_confirmed(&self) -> bool {
        self.base_confirmed
    }

    /// Commits ahead of base: the evidence of work.
    #[must_use]
    pub fn commits_ahead(&self) -> u32 {
        self.commits_ahead
    }

    /// Commits ahead of base the landing expects to end with: what the inspector saw, plus the commit
    /// this plan makes when it makes one.
    ///
    /// The reference measures its count after its own commit, so its receipt names this number and not
    /// the observed one. A clean tree adds nothing, and a tree whose only changes were runtime
    /// artifacts adds nothing either, because that commit is [`Step::CommitEmpty`].
    #[must_use]
    pub fn expected_commits_ahead(&self) -> u32 {
        self.expected_commits
    }

    /// The commit log from base to head, in the inspector's order.
    #[must_use]
    pub fn commit_log(&self) -> &[String] {
        &self.commit_log
    }

    /// The tree, split into work and runtime state.
    #[must_use]
    pub fn changes(&self) -> &Changes {
        &self.changes
    }

    /// Everything about this plan that differs from a plain landing, in a fixed order.
    #[must_use]
    pub fn deviations(&self) -> &[Deviation] {
        &self.deviations
    }

    /// The closure the plan ends with, if it ends with one.
    #[must_use]
    pub fn closure(&self) -> Option<&Closure> {
        self.steps.iter().find_map(|step| match step {
            Step::CloseSession { closure } => Some(closure),
            _ => None,
        })
    }

    /// The step that pushes, if the plan pushes.
    #[must_use]
    pub fn push_step(&self) -> Option<&Step> {
        self.steps
            .iter()
            .find(|step| matches!(step, Step::Push { .. }))
    }

    /// The pull request step, if the plan has one.
    #[must_use]
    pub fn pull_request_step(&self) -> Option<&Step> {
        self.steps.iter().find(|step| {
            matches!(
                step,
                Step::ReusePullRequest { .. } | Step::OpenPullRequest { .. }
            )
        })
    }

    /// The receipt step, if the plan has one.
    #[must_use]
    pub fn receipt_step(&self) -> Option<&Step> {
        self.steps.iter().find(|step| {
            matches!(
                step,
                Step::PostReceiptComment { .. }
                    | Step::ReceiptCommentExists { .. }
                    | Step::SkipReceiptComment { .. }
            )
        })
    }
}

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} story {} as {} on {} (base {}, {} ahead, tree {})",
            self.kind.as_str(),
            self.story,
            self.identity,
            self.branch,
            self.base,
            self.commits_ahead,
            self.changes
        )?;
        for deviation in &self.deviations {
            write!(f, "\n  deviation: {deviation}")?;
        }
        for (index, step) in self.steps.iter().enumerate() {
            write!(f, "\n  {}. {step}", index + 1)?;
        }
        Ok(())
    }
}

/// Plan the landing of one finished run.
///
/// The plan is [`PlanKind::NoChange`] when there is nothing to land -- a clean tree and nothing ahead,
/// or a tree whose only changes are runtime artifacts and nothing ahead -- and [`PlanKind::Landing`]
/// otherwise. Both are complete plans: a no-change plan still closes the session, because a session
/// left running is the failure this crate exists to prevent.
#[must_use]
pub fn plan_landing(
    request: &LandingRequest,
    observations: &Observations,
    policy: &Policy,
) -> Plan {
    let changes = Changes::classify(
        &observations.dirty,
        &observations.staging,
        &policy.artifacts,
    );
    // A plan that commits ends one commit further ahead than the inspector saw, and the receipt names
    // that number rather than the observed one: the reference measures its count after its commit.
    let expected_commits =
        observations.commits_ahead + u32::from(!changes.is_clean() && !changes.real().is_empty());
    let mut steps = worktree_steps(&changes, request, observations, policy);
    let mut deviations = Vec::new();

    // Commits ahead of base are the evidence of work, and runtime state is not work. With nothing
    // ahead and nothing but runtime state in the tree, there is nothing to land -- which is a change
    // from the reference, so it is named.
    let nothing_to_land = observations.commits_ahead == 0 && changes.real().is_empty();
    if nothing_to_land {
        if !changes.is_clean() {
            deviations.push(Deviation::RuntimeOnlyIsNoChange);
        }
        steps.push(Step::CloseSession {
            closure: Closure::no_change(),
        });
    } else {
        steps.push(Step::Push {
            branch: observations.branch.clone(),
        });

        let (pull_request_plan, external_ref) = pull_request_plan(request, observations, policy);
        steps.push(pull_request_plan);
        steps.push(receipt_step(
            request,
            observations,
            policy,
            expected_commits,
        ));
        steps.push(Step::CloseSession {
            closure: Closure::handed_off(external_ref),
        });
        // A story the ledger could not produce is not moved: the reference looks it up again for the
        // move and skips the move when the lookup finds nothing.
        if matches!(observations.story, StoryLookup::Found(_)) {
            steps.push(Step::MoveStoryToReview);
        }
    }

    if let PullRequestLookup::Unreadable { detail } = &observations.pull_request {
        deviations.push(Deviation::PullRequestListUnknown {
            detail: detail.clone(),
        });
    }
    if !observations.base_confirmed {
        deviations.push(Deviation::BaseUnconfirmed {
            branch: policy.base.preferred.clone(),
            detail: "the forge could not say whether the preferred branch exists".to_owned(),
        });
    }

    Plan {
        kind: if nothing_to_land {
            PlanKind::NoChange
        } else {
            PlanKind::Landing
        },
        story: request.story.clone(),
        identity: request.identity.clone(),
        subject: match &observations.story {
            StoryLookup::Found(subject) => Some(subject.clone()),
            _ => None,
        },
        branch: observations.branch.clone(),
        base: observations.base.clone(),
        base_confirmed: observations.base_confirmed,
        commits_ahead: observations.commits_ahead,
        expected_commits,
        commit_log: observations.commit_log.clone(),
        changes,
        steps,
        deviations: sorted_deviations(deviations),
    }
}

/// Plan a checkpoint for a turn that ran out of time.
///
/// A clean tree checkpoints nothing: there is nothing to make durable. A dirty tree commits what it
/// holds, minus the runtime state a checkpoint leaves out, records the short sha on the session, and
/// pushes -- so a timeout costs a turn and never the edits.
#[must_use]
pub fn plan_checkpoint(
    request: &LandingRequest,
    observations: &Observations,
    policy: &Policy,
) -> Plan {
    let changes = Changes::classify(
        &observations.dirty,
        &observations.staging,
        &policy.checkpoint_artifacts,
    );
    let mut steps = Vec::new();
    let mut deviations = Vec::new();

    if changes.is_clean() {
        steps.push(Step::CleanTree);
    } else {
        steps.push(Step::StageEverything);
        if !changes.artifacts().is_empty() {
            steps.push(Step::UnstageRuntimeArtifacts {
                paths: changes.artifacts().to_vec(),
            });
        }
        if changes.real().is_empty() {
            // The reference commits unconditionally here and the empty commit is refused by the tool
            // underneath it, which raises out of the checkpoint. Nothing to record is recorded.
            steps.push(Step::CommitEmpty);
        } else {
            steps.push(Step::Commit {
                message: policy.style.checkpoint_message(request.story.as_str()),
                paths: changes.real().to_vec(),
            });
            steps.push(Step::RecordCheckpoint {
                story: request.story.clone(),
            });
            steps.push(Step::Push {
                branch: observations.branch.clone(),
            });
        }
    }

    if !observations.base_confirmed {
        deviations.push(Deviation::BaseUnconfirmed {
            branch: policy.base.preferred.clone(),
            detail: "the forge could not say whether the preferred branch exists".to_owned(),
        });
    }

    Plan {
        kind: PlanKind::Checkpoint,
        story: request.story.clone(),
        identity: request.identity.clone(),
        subject: match &observations.story {
            StoryLookup::Found(subject) => Some(subject.clone()),
            _ => None,
        },
        branch: observations.branch.clone(),
        base: observations.base.clone(),
        base_confirmed: observations.base_confirmed,
        commits_ahead: observations.commits_ahead,
        expected_commits: observations.commits_ahead
            + u32::from(!changes.is_clean() && !changes.real().is_empty()),
        commit_log: observations.commit_log.clone(),
        changes,
        steps,
        deviations: sorted_deviations(deviations),
    }
}

/// The steps a tree contributes, whether or not there is anything ahead.
fn worktree_steps(
    changes: &Changes,
    request: &LandingRequest,
    observations: &Observations,
    policy: &Policy,
) -> Vec<Step> {
    if changes.is_clean() {
        return vec![Step::CleanTree];
    }

    let mut steps = vec![Step::StageEverything];
    if !changes.artifacts().is_empty() {
        steps.push(Step::UnstageRuntimeArtifacts {
            paths: changes.artifacts().to_vec(),
        });
    }
    if changes.real().is_empty() {
        // Nothing but runtime state was in the tree, so nothing remains staged. The reference records
        // this as `commit-empty`, and so does this crate: a body that already committed its own work
        // leaves exactly this, and it is not a failure.
        steps.push(Step::CommitEmpty);
    } else {
        let subject = match &observations.story {
            StoryLookup::Found(subject) => subject.as_str(),
            _ => request.story.as_str(),
        };
        steps.push(Step::Commit {
            message: policy.style.commit_message(request.story.as_str(), subject),
            paths: changes.real().to_vec(),
        });
    }
    steps
}

/// The pull request step and the reference the closure carries.
///
/// The reference is the address the plan already holds when one is open, and the pull request step's
/// own result when this plan opens it: a plan cannot know an address it has not been told, and an
/// executor that resolved the two by rendering both as an empty string would record a hand-off without
/// a pull request as if it had one.
fn pull_request_plan(
    request: &LandingRequest,
    observations: &Observations,
    policy: &Policy,
) -> (Step, ExternalRef) {
    if let PullRequestLookup::Found(reference) = &observations.pull_request {
        return (
            Step::ReusePullRequest {
                reference: reference.clone(),
            },
            ExternalRef::Known(reference.clone()),
        );
    }
    (
        Step::OpenPullRequest {
            head: observations.branch.clone(),
            base: observations.base.clone(),
            title: policy
                .style
                .pull_request_title(request.story.as_str(), &observations.branch),
            body: policy
                .style
                .pull_request_body(request.identity.as_str(), request.story.as_str()),
        },
        ExternalRef::FromPullRequestStep,
    )
}

/// The receipt step: post, recognise, or skip.
///
/// The order of the questions is the reference's: is there a story at all, and only then is the
/// comment list consulted. A story nobody could find skips the receipt, and the landing closes; an
/// unreadable comment list skips the receipt, and the landing closes -- because a landing that stopped
/// over a diagnostic leaves a finished run unlanded.
fn receipt_step(
    request: &LandingRequest,
    observations: &Observations,
    policy: &Policy,
    commits: u32,
) -> Step {
    let marker = policy
        .style
        .receipt_marker(request.identity.as_str(), &observations.branch);
    match (&observations.story, &observations.comments) {
        (StoryLookup::Absent, _) => Step::SkipReceiptComment {
            reason: SkipReason::NoStory,
            detail: "the ledger answered that the story is not there".to_owned(),
        },
        (StoryLookup::Unreadable { detail }, _) => Step::SkipReceiptComment {
            reason: SkipReason::StoryUnreadable,
            detail: detail.clone(),
        },
        (StoryLookup::Found(_), CommentList::Unreadable { detail }) => Step::SkipReceiptComment {
            reason: SkipReason::ReceiptUnknown,
            detail: detail.clone(),
        },
        (StoryLookup::Found(_), CommentList::Known(bodies)) => {
            if bodies.iter().any(|body| body.contains(&marker)) {
                Step::ReceiptCommentExists { marker }
            } else {
                let reference = match &observations.pull_request {
                    PullRequestLookup::Found(address) => Some(address.as_str()),
                    _ => None,
                };
                Step::PostReceiptComment {
                    marker,
                    body: policy.style.receipt_body(
                        request.identity.as_str(),
                        &observations.branch,
                        request.story.as_str(),
                        commits,
                        reference,
                    ),
                }
            }
        }
    }
}

/// Deviations in the one order they are reported in, whatever order they were noticed in.
fn sorted_deviations(mut deviations: Vec<Deviation>) -> Vec<Deviation> {
    deviations.sort_by_key(Deviation::rank);
    deviations.dedup();
    deviations
}
