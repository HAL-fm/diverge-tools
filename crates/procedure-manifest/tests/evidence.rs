//! Evidence on both outcomes, and the stops that produce them.
//!
//! Every executed step answers with an outcome, and the outcome cannot exist without its evidence:
//! there is one constructor, it takes an [`Evidence`], and it is not public. These tests put that to
//! work the only way a test can - they take every branch a run can reach, and check the record on
//! each, and check that the branch stopped where it should have.
//!
//! The failure branches are deliberately told apart by what the evidence says: a step whose own work
//! faulted has no refusing hook, and a step a hook refused names the hook and the stage. One record
//! cannot be read as the other.

use std::cell::{Cell, RefCell};

use procedure_manifest::{
    Evidence, Fault, Hook, HookRunner, MemoryBackflow, Procedure, ROLE_AUTHORITY, ROLE_CRITERIA,
    ROLE_EVIDENCE, Runner, Stage, Status, Step, StepBody, StepOutcome, StepRef,
};

fn hook(role: &str, name: &str) -> Hook {
    Hook::new(role, name).expect("a declared hook")
}

/// One step, two pre-hooks and two post-hooks, so "the rest did not run" is observable.
fn declaration() -> Procedure {
    let collect = Step::new("collect")
        .expect("a declared step")
        .with_pre_hook(hook(ROLE_AUTHORITY, "scope"))
        .expect("a pre-hook")
        .with_pre_hook(hook(ROLE_CRITERIA, "readiness"))
        .expect("a pre-hook")
        .with_post_hook(hook(ROLE_EVIDENCE, "record"))
        .expect("a post-hook")
        .with_post_hook(hook(ROLE_EVIDENCE, "seal"))
        .expect("a post-hook");
    Procedure::new("onboarding", [collect]).expect("a declaration")
}

/// A hook runner that records what it was asked to run and refuses one hook by name.
struct Hooks {
    refuse: Option<&'static str>,
    detail: bool,
    seen: RefCell<Vec<String>>,
}

impl Hooks {
    fn quiet() -> Self {
        Self {
            refuse: None,
            detail: true,
            seen: RefCell::new(Vec::new()),
        }
    }

    fn refusing(name: &'static str) -> Self {
        Self {
            refuse: Some(name),
            detail: true,
            seen: RefCell::new(Vec::new()),
        }
    }

    fn named(&self) -> Vec<String> {
        self.seen.borrow().clone()
    }
}

impl HookRunner for Hooks {
    fn run(&self, _step: &StepRef<'_>, stage: Stage, hook: &Hook) -> Result<(), Fault> {
        self.seen
            .borrow_mut()
            .push(format!("{}:{}", stage.as_str(), hook.name()));
        match self.refuse {
            Some(name) if name == hook.name() => {
                if self.detail {
                    Err(Fault::detailed(
                        "hook_refused",
                        format!("the {} hook {} refused", stage.as_str(), hook.name()),
                    )
                    .expect("a fault"))
                } else {
                    Err(Fault::new("hook_refused").expect("a fault"))
                }
            }
            _ => Ok(()),
        }
    }
}

/// A body that counts its calls and can fault.
struct Body {
    calls: Cell<usize>,
    refuse: Option<&'static str>,
}

impl Body {
    fn working() -> Self {
        Self {
            calls: Cell::new(0),
            refuse: None,
        }
    }

    fn faulting(code: &'static str) -> Self {
        Self {
            calls: Cell::new(0),
            refuse: Some(code),
        }
    }
}

impl StepBody for Body {
    fn perform(&self, _step: &StepRef<'_>) -> Result<(), Fault> {
        self.calls.set(self.calls.get() + 1);
        match self.refuse {
            Some(code) => Err(Fault::detailed(code, "the readings were empty").expect("a fault")),
            None => Ok(()),
        }
    }
}

fn run(hooks: &Hooks, body: &Body) -> (StepOutcome, String) {
    let procedure = declaration();
    let queue = MemoryBackflow::new();
    let identity = procedure
        .plan("collect")
        .expect("a declared step")
        .identity()
        .clone();
    let runner = Runner::new(&procedure, &queue);
    (
        runner.run("collect", hooks, body).expect("a run"),
        identity.as_str().to_owned(),
    )
}

/// A step that completes records evidence that says so, and names the step it is about.
#[test]
fn a_successful_step_records_evidence() {
    let hooks = Hooks::quiet();
    let body = Body::working();
    let (outcome, identity) = run(&hooks, &body);

    assert_eq!(outcome.status(), Status::Succeeded);
    assert!(!outcome.is_failure());
    assert_eq!(
        hooks.named(),
        vec![
            "pre:scope".to_owned(),
            "pre:readiness".to_owned(),
            "post:record".to_owned(),
            "post:seal".to_owned(),
        ],
        "every declared hook ran, in order"
    );
    assert_eq!(body.calls.get(), 1, "the work ran once");

    let evidence: &Evidence = outcome.evidence();
    assert_eq!(evidence.status(), Status::Succeeded);
    assert_eq!(evidence.code(), "completed");
    assert_eq!(evidence.step().as_str(), identity);
    assert_eq!(evidence.hook(), None, "nothing refused");
    assert_eq!(evidence.detail(), None, "a completion has no detail");
    assert!(!evidence.to_string().is_empty());
    assert!(evidence.to_string().contains("completed"));
}

/// A step whose own work faults records evidence that says what faulted.
#[test]
fn a_failed_step_records_evidence() {
    let hooks = Hooks::quiet();
    let body = Body::faulting("no_readings");
    let (outcome, identity) = run(&hooks, &body);

    assert_eq!(outcome.status(), Status::Failed);
    assert!(outcome.is_failure());

    let evidence = outcome.evidence();
    assert_eq!(evidence.status(), Status::Failed);
    assert_eq!(evidence.code(), "no_readings");
    assert_eq!(evidence.detail(), Some("the readings were empty"));
    assert_eq!(evidence.step().as_str(), identity);
    assert_eq!(
        evidence.hook(),
        None,
        "the work faulted, no hook refused: the two are told apart here"
    );

    // The declared post-hooks had not run yet, and did not run after the fault.
    assert_eq!(
        hooks.named(),
        vec!["pre:scope".to_owned(), "pre:readiness".to_owned()]
    );
}

/// A pre-hook that refuses stops the step before the work starts, and is recorded as evidence.
#[test]
fn a_refused_pre_hook_stops_the_step_and_is_recorded() {
    let hooks = Hooks::refusing("scope");
    let body = Body::working();
    let (outcome, identity) = run(&hooks, &body);

    assert_eq!(body.calls.get(), 0, "the work never started");
    assert_eq!(
        hooks.named(),
        vec!["pre:scope".to_owned()],
        "the hook after the one that refused did not run"
    );

    assert!(outcome.is_failure());
    let evidence = outcome.evidence();
    assert_eq!(evidence.code(), "hook_refused");
    assert_eq!(evidence.step().as_str(), identity);
    assert_eq!(
        evidence.detail(),
        Some("the pre hook scope refused"),
        "the refusal is recorded, not summarised"
    );
    let record = evidence.hook().expect("the hook that refused");
    assert_eq!(record.stage(), Stage::Pre);
    assert!(record.stage().is_pre());
    assert_eq!(record.hook().name(), "scope");
    assert_eq!(record.hook().role().as_str(), "authority");
    assert!(evidence.to_string().contains("scope"));
}

/// A post-hook that refuses fails the step even though the work was done, and the hooks after it do
/// not run.
#[test]
fn a_refused_post_hook_fails_a_step_whose_work_succeeded() {
    let hooks = Hooks::refusing("record");
    let body = Body::working();
    let (outcome, _) = run(&hooks, &body);

    assert_eq!(body.calls.get(), 1, "the work ran");
    assert_eq!(
        hooks.named(),
        vec![
            "pre:scope".to_owned(),
            "pre:readiness".to_owned(),
            "post:record".to_owned(),
        ],
        "the post-hook after the one that refused did not run"
    );

    assert!(outcome.is_failure(), "a post-hook is part of the step");
    let record = outcome.evidence().hook().expect("the hook that refused");
    assert_eq!(record.stage(), Stage::Post);
    assert!(!record.stage().is_pre());
    assert_eq!(record.hook().name(), "record");
}

/// A hook that refuses without a detail records the refusal with no detail rather than inventing one.
#[test]
fn a_refusal_without_a_detail_records_no_detail() {
    let mut hooks = Hooks::refusing("readiness");
    hooks.detail = false;
    let body = Body::working();
    let (outcome, _) = run(&hooks, &body);

    let evidence = outcome.evidence();
    assert_eq!(evidence.code(), "hook_refused");
    assert_eq!(evidence.detail(), None);
    assert_eq!(
        evidence
            .hook()
            .expect("the hook that refused")
            .hook()
            .name(),
        "readiness"
    );
}

/// Every branch a run can reach answers an outcome that carries its own evidence, and the evidence
/// agrees with the outcome it is on.
///
/// This is the test the "one constructor" rule exists for: it walks the four endpoints - complete,
/// work faulted, pre-hook refused, post-hook refused - and checks the record on each, so the
/// property is exercised rather than asserted in prose.
#[test]
fn every_outcome_carries_evidence() {
    let cases: Vec<(&str, Hooks, Body, Status)> = vec![
        (
            "complete",
            Hooks::quiet(),
            Body::working(),
            Status::Succeeded,
        ),
        (
            "work faulted",
            Hooks::quiet(),
            Body::faulting("no_readings"),
            Status::Failed,
        ),
        (
            "pre-hook refused",
            Hooks::refusing("scope"),
            Body::working(),
            Status::Failed,
        ),
        (
            "post-hook refused",
            Hooks::refusing("seal"),
            Body::working(),
            Status::Failed,
        ),
    ];

    for (what, hooks, body, expected) in cases {
        let (outcome, identity) = run(&hooks, &body);
        let evidence = outcome.evidence();

        assert_eq!(evidence.status(), expected, "{what}: the status");
        assert_eq!(
            outcome.status(),
            evidence.status(),
            "{what}: one status, not two"
        );
        assert_eq!(
            outcome.is_failure(),
            evidence.status().is_failure(),
            "{what}: is_failure agrees with the evidence"
        );
        assert_eq!(evidence.step().as_str(), identity, "{what}: the step");
        assert!(!evidence.code().is_empty(), "{what}: a coded reason");
        assert!(!evidence.to_string().is_empty(), "{what}: a record to read");
        assert_eq!(
            evidence.status().as_str(),
            if expected == Status::Succeeded {
                "succeeded"
            } else {
                "failed"
            },
            "{what}: the spelling of the status"
        );
    }
}
