//! A fake world, its three seams, and an executor that performs a plan against it.
//!
//! The crate plans and never acts, so the only way to test a landing end to end is to write down what
//! a worktree, a forge and a ledger would do. That is this module: one `State` behind a `RefCell`, three
//! views over it that implement the crate's traits, and `execute`, which walks a plan and mutates the
//! state the way the reference's version-control and HTTP calls would.
//!
//! The executor models the reference's responses, not just the happy path: a pull request open that
//! returns nothing, a comment post that fails, a closure that is refused, a checkpoint sha that cannot
//! be recorded. That is what lets a test show the plan's state rather than the planner's opinion.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use landing_evidence::{
    ExternalRef, ForgeView, LandingRequest, LedgerView, Observations, Plan, Policy, ReadError,
    Refusal, Step, StepStatus, Tag, Trail, WorktreeInspector, observe, plan_checkpoint,
    plan_landing,
};

/// Which seam refuses, and which action fails.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Faults {
    pub branch: bool,
    pub dirty: bool,
    pub staged: bool,
    pub commits_ahead: bool,
    pub commit_log: bool,
    pub base_check: bool,
    pub pull_requests: bool,
    pub story: bool,
    pub comments: bool,
    pub push: bool,
    pub open_pull_request: bool,
    pub comment_post: bool,
    pub close: bool,
    pub story_move: bool,
    pub checkpoint_record: bool,
}

/// One closure write, resolved: what an executor would have sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosureWrite {
    pub state: &'static str,
    pub reason: &'static str,
    pub target: &'static str,
    pub external_ref: Option<String>,
}

/// The world a plan runs against.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub branch: String,
    pub dirty: Vec<String>,
    pub staging: Vec<String>,
    /// Branches that exist on the forge.
    pub branches: Vec<String>,
    /// Commits ahead, per base.
    pub ahead: BTreeMap<String, u32>,
    /// The commit log, per base.
    pub log: BTreeMap<String, Vec<String>>,
    /// Open pull requests, by head.
    pub pulls: BTreeMap<String, String>,
    pub subject: Option<String>,
    pub story_present: bool,
    pub comments: Vec<String>,
    pub closures: Vec<ClosureWrite>,
    pub story_state: Option<String>,
    pub checkpoint: Option<String>,
    pub pushes: u32,
    pub commits: Vec<String>,
}

impl State {
    /// The world every landing test starts from: one branch with a pull request waiting to be opened.
    pub fn landing() -> Self {
        let mut ahead = BTreeMap::new();
        ahead.insert("working".to_owned(), 2);
        let mut log = BTreeMap::new();
        log.insert(
            "working".to_owned(),
            vec![
                "b2 landing-evidence: the plan and its trail".to_owned(),
                "a1 landing-evidence: observations and seams".to_owned(),
            ],
        );
        Self {
            branch: "story/48-landing-evidence".to_owned(),
            dirty: Vec::new(),
            staging: Vec::new(),
            branches: vec!["main".to_owned(), "working".to_owned()],
            ahead,
            log,
            pulls: BTreeMap::new(),
            subject: Some("landing evidence".to_owned()),
            story_present: true,
            comments: Vec::new(),
            closures: Vec::new(),
            story_state: Some("Assigned".to_owned()),
            checkpoint: None,
            pushes: 0,
            commits: Vec::new(),
        }
    }

    /// The same world with a dirty tree.
    pub fn dirty(mut self, paths: &[&str]) -> Self {
        self.dirty = paths.iter().map(|path| (*path).to_owned()).collect();
        self
    }

    /// The same world with nothing ahead of base.
    pub fn nothing_ahead(mut self) -> Self {
        self.ahead.insert("working".to_owned(), 0);
        self
    }

    /// The same world with a pull request already open for the branch.
    pub fn pull_request_open(mut self, address: &str) -> Self {
        self.pulls
            .insert("story/48-landing-evidence".to_owned(), address.to_owned());
        self
    }

    /// The same world with a receipt already on the story.
    pub fn receipt_posted(mut self, body: &str) -> Self {
        self.comments.push(body.to_owned());
        self
    }

    /// The same world with no story in the ledger.
    pub fn story_absent(mut self) -> Self {
        self.story_present = false;
        self.subject = None;
        self
    }
}

/// The world, shared by the three views and the executor.
#[derive(Debug, Clone, Default)]
pub struct World {
    pub state: Rc<RefCell<State>>,
    pub faults: Faults,
    pub base: String,
}

impl World {
    /// A world from a state, defaulting the base to `working`.
    pub fn new(state: State) -> Self {
        Self {
            state: Rc::new(RefCell::new(state)),
            faults: Faults::default(),
            base: "working".to_owned(),
        }
    }

    /// The same world with a seam or an action failing.
    pub fn failing(mut self, faults: Faults) -> Self {
        self.faults = faults;
        self
    }

    /// Read the three seams.
    pub fn observe(
        &self,
        request: &LandingRequest,
        policy: &Policy,
    ) -> Result<Observations, Refusal> {
        let mut worktree = Worktree {
            state: Rc::clone(&self.state),
            faults: self.faults.clone(),
        };
        let mut forge = Forge {
            state: Rc::clone(&self.state),
            faults: self.faults.clone(),
        };
        let mut ledger = Ledger {
            state: Rc::clone(&self.state),
            faults: self.faults.clone(),
        };
        observe(request, &mut worktree, &mut forge, &mut ledger, policy)
    }

    /// Read the seams and plan a landing. Panics when the read is refused: a test that wanted a
    /// refusal calls `observe` itself.
    pub fn plan(&self, request: &LandingRequest, policy: &Policy) -> Plan {
        let observations = self
            .observe(request, policy)
            .expect("the fake world is readable");
        plan_landing(request, &observations, policy)
    }

    /// Read the seams and plan a checkpoint.
    pub fn plan_checkpoint(&self, request: &LandingRequest, policy: &Policy) -> Plan {
        let observations = self
            .observe(request, policy)
            .expect("the fake world is readable");
        plan_checkpoint(request, &observations, policy)
    }

    /// The state, for an assertion about what the plan did to it.
    pub fn state(&self) -> std::cell::Ref<'_, State> {
        self.state.borrow()
    }
}

/// The worktree seam over a `State`.
pub struct Worktree {
    state: Rc<RefCell<State>>,
    faults: Faults,
}

impl WorktreeInspector for Worktree {
    fn branch(&mut self) -> Result<String, ReadError> {
        if self.faults.branch {
            return Err(ReadError::new("the tree has no branch: detached head"));
        }
        Ok(self.state.borrow().branch.clone())
    }

    fn dirty_paths(&mut self) -> Result<Vec<String>, ReadError> {
        if self.faults.dirty {
            return Err(ReadError::new("the tree could not be read"));
        }
        Ok(self.state.borrow().dirty.clone())
    }

    fn staged_paths(&mut self) -> Result<Vec<String>, ReadError> {
        if self.faults.staged {
            return Err(ReadError::new("the index could not be read"));
        }
        Ok(self.state.borrow().staging.clone())
    }

    fn commits_ahead(&mut self, base: &str) -> Result<u32, ReadError> {
        if self.faults.commits_ahead {
            return Err(ReadError::new(format!("no such revision: {base}")));
        }
        Ok(self.state.borrow().ahead.get(base).copied().unwrap_or(0))
    }

    fn commit_log(&mut self, base: &str) -> Result<Vec<String>, ReadError> {
        if self.faults.commit_log {
            return Err(ReadError::new(format!("no such revision: {base}")));
        }
        Ok(self
            .state
            .borrow()
            .log
            .get(base)
            .cloned()
            .unwrap_or_default())
    }
}

/// The forge seam over a `State`.
pub struct Forge {
    state: Rc<RefCell<State>>,
    faults: Faults,
}

impl ForgeView for Forge {
    fn branch_exists(&mut self, branch: &str) -> Result<bool, ReadError> {
        if self.faults.base_check {
            return Err(ReadError::new("the forge could not list branches"));
        }
        Ok(self
            .state
            .borrow()
            .branches
            .iter()
            .any(|name| name == branch))
    }

    fn open_pull_request(&mut self, head: &str) -> Result<Option<String>, ReadError> {
        if self.faults.pull_requests {
            return Err(ReadError::new("the forge could not list pull requests"));
        }
        Ok(self.state.borrow().pulls.get(head).cloned())
    }
}

/// The ledger seam over a `State`.
pub struct Ledger {
    state: Rc<RefCell<State>>,
    faults: Faults,
}

impl LedgerView for Ledger {
    fn story_subject(&mut self, _story: &Tag) -> Result<Option<String>, ReadError> {
        if self.faults.story {
            return Err(ReadError::new("the ledger could not be reached"));
        }
        let state = self.state.borrow();
        Ok(if state.story_present {
            state.subject.clone()
        } else {
            None
        })
    }

    fn comments(&mut self, _story: &Tag) -> Result<Vec<String>, ReadError> {
        if self.faults.comments {
            return Err(ReadError::new("the comment list could not be read"));
        }
        Ok(self.state.borrow().comments.clone())
    }
}

/// Perform a plan against the world, one step at a time, until it is complete or it stops.
pub fn execute(trail: &mut Trail, world: &World) {
    let mut pull_request: Option<String> = None;
    while let Some(step) = trail.next().cloned() {
        let status = perform(&step, world, &mut pull_request);
        if trail.advance(status).is_err() {
            break;
        }
    }
}

/// What one step did to the world.
fn perform(step: &Step, world: &World, pull_request: &mut Option<String>) -> StepStatus {
    let faults = &world.faults;
    match step {
        Step::CleanTree | Step::CommitEmpty => StepStatus::done(),
        Step::StageEverything => {
            let mut state = world.state.borrow_mut();
            let mut staging = state.staging.clone();
            staging.extend(state.dirty.iter().cloned());
            staging.sort();
            staging.dedup();
            state.staging = staging;
            StepStatus::done()
        }
        Step::UnstageRuntimeArtifacts { paths } => {
            let mut state = world.state.borrow_mut();
            state.staging.retain(|path| !paths.contains(path));
            StepStatus::done()
        }
        Step::Commit { message, .. } => {
            let mut state = world.state.borrow_mut();
            state.commits.push(message.clone());
            state.staging.clear();
            state.dirty.clear();
            *state.ahead.entry(world.base.clone()).or_insert(0) += 1;
            StepStatus::done()
        }
        Step::Push { .. } => {
            if faults.push {
                return StepStatus::failed("the forge refused the push");
            }
            world.state.borrow_mut().pushes += 1;
            StepStatus::done()
        }
        Step::ReusePullRequest { reference } => {
            *pull_request = Some(reference.clone());
            StepStatus::produced(reference.clone())
        }
        Step::OpenPullRequest { head, .. } => {
            if faults.open_pull_request {
                // The reference returns no pull request and carries on.
                return StepStatus::failed("the forge answered 422 for the pull request");
            }
            let address = format!("https://forge.example/story/pull/{}", head.len());
            world
                .state
                .borrow_mut()
                .pulls
                .insert(head.clone(), address.clone());
            *pull_request = Some(address.clone());
            StepStatus::produced(address)
        }
        Step::PostReceiptComment { body, .. } => {
            if faults.comment_post {
                return StepStatus::failed("the ledger answered 500 for the comment");
            }
            world.state.borrow_mut().comments.push(body.clone());
            StepStatus::done()
        }
        Step::ReceiptCommentExists { .. } | Step::SkipReceiptComment { .. } => StepStatus::done(),
        Step::CloseSession { closure } => {
            if faults.close {
                return StepStatus::failed("the closure reason was refused by the session");
            }
            let external_ref = match &closure.external_ref {
                ExternalRef::Known(address) => Some(address.clone()),
                ExternalRef::FromPullRequestStep => pull_request.clone(),
                ExternalRef::Absent => None,
            };
            world.state.borrow_mut().closures.push(ClosureWrite {
                state: closure.state.as_str(),
                reason: closure.reason.as_str(),
                target: closure.target.as_str(),
                external_ref,
            });
            StepStatus::done()
        }
        Step::MoveStoryToReview => {
            if faults.story_move {
                return StepStatus::failed("the ledger answered 409 for the workflow state");
            }
            world.state.borrow_mut().story_state = Some("Review".to_owned());
            StepStatus::done()
        }
        Step::RecordCheckpoint { .. } => {
            if faults.checkpoint_record {
                return StepStatus::failed("the session could not be written");
            }
            world.state.borrow_mut().checkpoint = Some("c0ffee1".to_owned());
            StepStatus::produced("c0ffee1")
        }
    }
}

/// The story every test lands.
pub fn request() -> LandingRequest {
    LandingRequest::new(
        Tag::parse("48").expect("48 is a tag"),
        Tag::parse("worker").expect("worker is a tag"),
    )
}

/// The policy every test uses unless it is about the policy.
pub fn policy() -> Policy {
    Policy::default()
}

/// The rendered steps of a plan, for a readable assertion.
pub fn steps(plan: &Plan) -> Vec<String> {
    plan.steps().iter().map(ToString::to_string).collect()
}
