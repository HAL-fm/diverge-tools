//! What a finished run looks like from outside it, and the three seams that say so.
//!
//! [`observe`] asks three questions of three seams and folds the answers into one [`Observations`]
//! value. The value is inert: planning is arithmetic over it, so a test can build one by hand and a
//! plan can be replayed against a recorded one.
//!
//! # Three absences, three different answers
//!
//! The whole crate turns on telling a failed read from an empty answer, so the types here keep them
//! apart:
//!
//! | the seam said | the observation | what a plan does with it |
//! |---|---|---|
//! | the story is there | [`StoryLookup::Found`] | the subject goes in the commit message |
//! | the story is not there | [`StoryLookup::Absent`] | the receipt is skipped, the landing closes |
//! | the story could not be read | [`StoryLookup::Unreadable`] | the same skip, named differently |
//! | the comment list is empty | [`CommentList::Known`] with nothing in it | a receipt is posted |
//! | the comment list could not be read | [`CommentList::Unreadable`] | **nothing is posted**: an unread list is unknown, not empty |
//!
//! A seam that reports an error is a seam that could not answer. Folding that into "no comments" is
//! how one run leaves two receipts on one story, and it is the single mistake this module exists to
//! make impossible.

use std::fmt;

use crate::plan::LandingRequest;
use crate::{Policy, Refusal, Tag};

/// What the forge said about an open pull request for a head.
///
/// Three answers, and the third is not the second: a forge that could not list its pull requests is
/// not a forge with none open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullRequestLookup {
    /// One is open, at this address.
    Found(String),
    /// The forge answered and none is open for this head.
    NoneOpen,
    /// The forge could not answer.
    Unreadable {
        /// What the seam said.
        detail: String,
    },
}

/// What the ledger said about a story.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoryLookup {
    /// The story is there, with this subject.
    Found(String),
    /// The ledger answered and the story is not there.
    Absent,
    /// The ledger could not answer.
    Unreadable {
        /// What the seam said.
        detail: String,
    },
}

/// What the ledger said about the comments on a story.
///
/// A list nobody could read is [`CommentList::Unreadable`], never [`CommentList::Known`] with nothing
/// in it: a plan that posts a receipt on top of an unread list can post the same receipt twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommentList {
    /// The ledger answered, with these bodies in any order.
    Known(Vec<String>),
    /// The ledger could not answer.
    Unreadable {
        /// What the seam said.
        detail: String,
    },
}

impl CommentList {
    /// Whether a comment body contains this marker, when the list was read at all.
    ///
    /// `None` is the unread case, so a caller cannot write `unwrap_or(false)` by accident and turn
    /// "unknown" into "not there".
    #[must_use]
    pub fn contains_marker(&self, marker: &str) -> Option<bool> {
        match self {
            Self::Known(bodies) => Some(bodies.iter().any(|body| body.contains(marker))),
            Self::Unreadable { .. } => None,
        }
    }
}

/// Why a seam could not answer.
///
/// Deliberately not [`Refusal`]: a seam reports what its tool said, and [`observe`] wraps that in the
/// crate's own vocabulary so the diagnostic reads "the open pull requests could not be read: ..."
/// whatever the implementation chose to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadError {
    detail: String,
}

impl ReadError {
    /// Report a failed read.
    pub fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }

    /// What the seam said.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)
    }
}

impl std::error::Error for ReadError {}

impl From<String> for ReadError {
    fn from(detail: String) -> Self {
        Self { detail }
    }
}

impl From<&str> for ReadError {
    fn from(detail: &str) -> Self {
        Self {
            detail: detail.to_owned(),
        }
    }
}

/// The worktree seam: the branch, what is dirty, what is staged, and the evidence of work.
///
/// An implementation shells out to a version-control tool, reads a file, or replays a recording. This
/// crate does none of those, and the trait is why: the five questions below are the whole of what a
/// landing may know about a tree.
///
/// Paths are reported as the tool reports them: relative to the worktree root, `/`-separated, with no
/// trailing slash. This crate sorts and deduplicates them, so an implementation need not.
pub trait WorktreeInspector {
    /// The branch the worktree is on, as the tool spells it.
    ///
    /// # Errors
    ///
    /// A [`ReadError`] when the tree has no branch, which is a detached head and not a landing target.
    fn branch(&mut self) -> Result<String, ReadError>;

    /// Every path with a change the tree has not committed: staged, unstaged or untracked.
    ///
    /// # Errors
    ///
    /// A [`ReadError`] when the tree cannot be read.
    fn dirty_paths(&mut self) -> Result<Vec<String>, ReadError>;

    /// The paths that are already staged, which is not the same question as what is dirty.
    ///
    /// # Errors
    ///
    /// A [`ReadError`] when the tree cannot be read.
    fn staged_paths(&mut self) -> Result<Vec<String>, ReadError>;

    /// How many commits `HEAD` is ahead of `base`. This is the evidence of work.
    ///
    /// # Errors
    ///
    /// A [`ReadError`] when the base is not a revision the tree knows, because a count nobody can
    /// compute is not zero.
    fn commits_ahead(&mut self, base: &str) -> Result<u32, ReadError>;

    /// The commit log from `base` to `HEAD`, newest first or oldest first: the inspector's order,
    /// which is the history itself and is kept as it arrives.
    ///
    /// # Errors
    ///
    /// A [`ReadError`] when the base is not a revision the tree knows.
    fn commit_log(&mut self, base: &str) -> Result<Vec<String>, ReadError>;
}

/// The forge seam: does a branch exist, and is a pull request already open for a head?
pub trait ForgeView {
    /// Whether the repository has this branch.
    ///
    /// # Errors
    ///
    /// A [`ReadError`] when the forge could not answer. A failed answer is not "no": [`observe`]
    /// records it and the plan states it.
    fn branch_exists(&mut self, branch: &str) -> Result<bool, ReadError>;

    /// The address of the open pull request whose head is `head`, if there is one.
    ///
    /// # Errors
    ///
    /// A [`ReadError`] when the forge could not list them, which is not the same as "none is open".
    fn open_pull_request(&mut self, head: &str) -> Result<Option<String>, ReadError>;
}

/// The ledger seam: the story's subject, and the comments already on it.
pub trait LedgerView {
    /// The story's subject, if the story is there.
    ///
    /// # Errors
    ///
    /// A [`ReadError`] when the ledger could not answer. `Ok(None)` is a story that is not there; an
    /// error is a lookup that failed, and the two are different skips.
    fn story_subject(&mut self, story: &Tag) -> Result<Option<String>, ReadError>;

    /// The bodies of the comments on the story, in any order. Only whether one contains the receipt
    /// marker is asked of them.
    ///
    /// # Errors
    ///
    /// A [`ReadError`] when the ledger could not list them. `Ok(vec![])` is a story with no comments;
    /// an error is a list nobody read, and a plan treats the second as unknown rather than empty.
    fn comments(&mut self, story: &Tag) -> Result<Vec<String>, ReadError>;
}

/// One finished run, as three seams reported it.
///
/// Built by [`observe`] or by hand. Every list this crate can order is sorted and deduplicated here,
/// so two observers that saw the same paths in different orders produce the same value and the same
/// plan; the commit log is the one list kept as it arrived, because its order is the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observations {
    /// The branch the worktree is on.
    pub branch: String,
    /// The base the evidence was measured against.
    pub base: String,
    /// Whether the base is confirmed to exist. False when the preferred branch could not be checked
    /// and the fallback was used anyway; the plan names that as a deviation.
    pub base_confirmed: bool,
    /// Every changed path, sorted and deduplicated.
    pub dirty: Vec<String>,
    /// Every staged path, sorted and deduplicated.
    pub staging: Vec<String>,
    /// Commits ahead of base.
    pub commits_ahead: u32,
    /// The commit log from base to `HEAD`, in the inspector's order.
    pub commit_log: Vec<String>,
    /// The open pull request for this branch, if the forge answered.
    pub pull_request: PullRequestLookup,
    /// The story's subject, if the ledger answered.
    pub story: StoryLookup,
    /// The comments already on the story, if the ledger answered.
    pub comments: CommentList,
}

/// Read one finished run through the three seams.
///
/// The reads happen in a stated order -- branch, dirty paths, staged paths, base, commits ahead,
/// commit log, open pull request, story, comments -- so two implementations that fail the same way
/// answer the same refusal. A worktree or base read that fails is a [`Refusal`]: no plan can be made
/// from a tree nobody could read. A forge or ledger read that fails is not a refusal; it is an
/// observation (`Unreadable`) and the plan is made around it, because a landing that stopped for an
/// unread comment list would leave a finished run unlanded over a diagnostic.
///
/// # Errors
///
/// [`Refusal::Unreadable`] naming which worktree or base observation could not be read.
pub fn observe(
    request: &LandingRequest,
    worktree: &mut dyn WorktreeInspector,
    forge: &mut dyn ForgeView,
    ledger: &mut dyn LedgerView,
    policy: &Policy,
) -> Result<Observations, Refusal> {
    fn unreadable(what: &'static str) -> impl FnOnce(ReadError) -> Refusal {
        move |error| Refusal::Unreadable {
            what,
            detail: error.detail().to_owned(),
        }
    }

    let branch = worktree
        .branch()
        .map_err(unreadable("the worktree branch"))?;
    let dirty = sorted(
        worktree
            .dirty_paths()
            .map_err(unreadable("the dirty paths"))?,
    );
    let staging = sorted(
        worktree
            .staged_paths()
            .map_err(unreadable("the staged paths"))?,
    );

    let (base, base_confirmed) = match request.base() {
        // A caller that names a base has decided; the reference does not check it either.
        Some(named) => (named.to_owned(), true),
        None => match forge.branch_exists(&policy.base.preferred) {
            Ok(true) => (policy.base.preferred.clone(), true),
            Ok(false) => (policy.base.fallback.clone(), true),
            Err(_) => (policy.base.fallback.clone(), false),
        },
    };

    let commits_ahead = worktree
        .commits_ahead(&base)
        .map_err(unreadable("the commits ahead of base"))?;
    let commit_log = worktree
        .commit_log(&base)
        .map_err(unreadable("the commit log"))?;

    let pull_request = match forge.open_pull_request(&branch) {
        Ok(Some(address)) => PullRequestLookup::Found(address),
        Ok(None) => PullRequestLookup::NoneOpen,
        Err(error) => PullRequestLookup::Unreadable {
            detail: error.detail().to_owned(),
        },
    };

    let story = match ledger.story_subject(request.story()) {
        Ok(Some(subject)) => StoryLookup::Found(subject),
        Ok(None) => StoryLookup::Absent,
        Err(error) => StoryLookup::Unreadable {
            detail: error.detail().to_owned(),
        },
    };

    let comments = match ledger.comments(request.story()) {
        Ok(bodies) => CommentList::Known(bodies),
        Err(error) => CommentList::Unreadable {
            detail: error.detail().to_owned(),
        },
    };

    Ok(Observations {
        branch,
        base,
        base_confirmed,
        dirty,
        staging,
        commits_ahead,
        commit_log,
        pull_request,
        story,
        comments,
    })
}

/// A path list in one order, whatever order it arrived in.
fn sorted(mut paths: Vec<String>) -> Vec<String> {
    paths.sort();
    paths.dedup();
    paths
}
