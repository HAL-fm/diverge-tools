//! Declared steps, declared hooks, and a plan that reports what was written.
//!
//! The first property the crate exists for: a procedure declares its steps, and a step it does not
//! declare is refused. Nothing is implied - not an empty plan, not a near match, not a default - and
//! the refusal leaves no trace in the queue, because there was no step to record.
//!
//! The second is the plan: the pre-hooks and post-hooks of a step, in the order they were declared,
//! with roles carried as data so a deployment can name its own and get the same behaviour.

use procedure_manifest::{
    BackflowStore, Child, Fault, Hook, HookRunner, MemoryBackflow, Plan, Procedure, ROLE_AUTHORITY,
    ROLE_CRITERIA, ROLE_EVIDENCE, Refusal, Role, Runner, Stage, Step, StepBody, StepRef,
};

fn hook(role: &str, name: &str) -> Hook {
    Hook::new(role, name).expect("a declared hook")
}

/// A declaration with one richly hooked step and one bare one.
fn declaration() -> Procedure {
    let collect = Step::new("collect")
        .expect("a declared step")
        .with_pre_hook(hook(ROLE_AUTHORITY, "scope"))
        .expect("a pre-hook")
        .with_pre_hook(hook(ROLE_CRITERIA, "readiness"))
        .expect("a pre-hook")
        .with_post_hook(hook(ROLE_EVIDENCE, "record"))
        .expect("a post-hook")
        .with_child(Child::new("audit").expect("a child"))
        .expect("a child");
    let audit = Step::new("audit").expect("a declared step");
    Procedure::new("onboarding", [collect, audit]).expect("a declaration")
}

struct QuietHooks;

impl HookRunner for QuietHooks {
    fn run(&self, _step: &StepRef<'_>, _stage: Stage, _hook: &Hook) -> Result<(), Fault> {
        Ok(())
    }
}

struct QuietBody;

impl StepBody for QuietBody {
    fn perform(&self, _step: &StepRef<'_>) -> Result<(), Fault> {
        Ok(())
    }
}

fn code<T>(result: Result<T, Refusal>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(refusal) => refusal.code(),
    }
}

/// A step the procedure does not declare is refused, and the refusal names what was asked for.
#[test]
fn an_undeclared_step_is_refused() {
    let procedure = declaration();
    for name in ["collectt", "Collect", "audit2", "step", "onboarding"] {
        let refusal = procedure.step(name).expect_err("a refusal");
        assert_eq!(refusal.code(), "undeclared_step");
        assert_eq!(refusal, Refusal::UndeclaredStep(name.to_owned()));
    }
    assert_eq!(code(procedure.step("")), "undeclared_step");
    assert_eq!(code(procedure.step(" collect")), "undeclared_step");
    assert_eq!(code(procedure.step("collect ")), "undeclared_step");
    assert_eq!(code(procedure.plan("collect ")), "undeclared_step");
}

/// The runner refuses an undeclared step too, and queues nothing: there is no step to have failed.
#[test]
fn an_undeclared_step_is_refused_by_a_run_and_queues_nothing() {
    let procedure = declaration();
    let queue = MemoryBackflow::new();
    let runner = Runner::new(&procedure, &queue);

    let refused = runner
        .run("collet", &QuietHooks, &QuietBody)
        .expect_err("a refusal");
    assert_eq!(refused.code(), "undeclared_step");
    assert_eq!(queue.queued().expect("a readable queue"), 0);
    assert!(queue.snapshot().expect("a readable queue").is_empty());
}

/// A declared step runs, so the refusal above is about the declaration and not about running at all.
#[test]
fn a_declared_step_runs() {
    let procedure = declaration();
    let queue = MemoryBackflow::new();
    let runner = Runner::new(&procedure, &queue);

    let outcome = runner
        .run("collect", &QuietHooks, &QuietBody)
        .expect("a run");
    assert!(!outcome.is_failure());
    assert_eq!(queue.queued().expect("a readable queue"), 0);
}

/// The plan lists the pre-hooks and post-hooks in the order they were declared.
#[test]
fn the_plan_lists_the_hooks_in_declared_order() {
    let procedure = declaration();
    let plan = procedure.plan("collect").expect("a declared step");

    let pre: Vec<(&str, &str)> = plan
        .pre()
        .iter()
        .map(|hook| (hook.role().as_str(), hook.name()))
        .collect();
    assert_eq!(
        pre,
        vec![("authority", "scope"), ("criteria", "readiness")],
        "the pre-hooks are in the order they were declared"
    );
    assert_eq!(plan.post().len(), 1);
    assert_eq!(plan.post()[0].name(), "record");
    assert_eq!(plan.post()[0].role().as_str(), "evidence");

    // The whole plan, in running order: every pre-hook, then every post-hook.
    let running: Vec<(Stage, &str)> = plan
        .hooks()
        .map(|(stage, hook)| (stage, hook.name()))
        .collect();
    assert_eq!(
        running,
        vec![
            (Stage::Pre, "scope"),
            (Stage::Pre, "readiness"),
            (Stage::Post, "record"),
        ]
    );
    assert_eq!(plan.name(), "collect");
}

/// A plan built twice from one declaration is the same plan twice.
#[test]
fn the_plan_is_the_same_every_time() {
    let procedure = declaration();
    let first = procedure.plan("collect").expect("a declared step");
    let second = procedure.plan("collect").expect("a declared step");
    let third = procedure.step("collect").expect("a declared step").plan();

    assert_eq!(first, second);
    assert_eq!(first, third);
    assert_eq!(first.identity(), third.identity());
    assert_eq!(
        first.pre().iter().map(Hook::name).collect::<Vec<&str>>(),
        third.pre().iter().map(Hook::name).collect::<Vec<&str>>()
    );
}

/// Roles are data: the three the contract names are conventions, and any other slug is a role with
/// the same standing. Nothing renames one, drops one or treats one specially.
#[test]
fn roles_are_data_and_not_a_closed_set() {
    assert_eq!(ROLE_AUTHORITY, "authority");
    assert_eq!(ROLE_CRITERIA, "criteria");
    assert_eq!(ROLE_EVIDENCE, "evidence");

    let step = Step::new("collect")
        .expect("a declared step")
        .with_pre_hook(hook("review", "second-reader"))
        .expect("a pre-hook")
        .with_pre_hook(hook("authority", "scope"))
        .expect("a pre-hook")
        .with_post_hook(hook("retention", "ten-years"))
        .expect("a post-hook");
    let procedure = Procedure::new("onboarding", [step]).expect("a declaration");
    let plan = procedure.plan("collect").expect("a declared step");

    let names: Vec<&str> = plan.pre().iter().map(Hook::name).collect();
    assert_eq!(names, vec!["second-reader", "scope"]);
    assert_eq!(plan.post()[0].role().as_str(), "retention");

    let review = Role::new("review").expect("a role");
    let found: Vec<&str> = plan
        .in_role(&review)
        .into_iter()
        .map(|(_, hook)| hook.name())
        .collect();
    assert_eq!(found, vec!["second-reader"]);

    // A role no hook was declared under answers an empty list, which is an answer and not a refusal.
    assert!(
        plan.in_role(&Role::new("evidence").expect("a role"))
            .is_empty()
    );

    // A role named `authority` on another step is the same value, not a second kind of thing.
    assert_eq!(
        Role::new(ROLE_AUTHORITY).expect("a role"),
        Role::new("authority").expect("a role")
    );
}

/// One step name, one step. A procedure that declared the same name twice could not say which one a
/// run would reach.
#[test]
fn a_repeated_step_name_is_refused() {
    let first = Step::new("collect").expect("a declared step");
    let second = Step::new("collect").expect("a declared step");
    let refused = Procedure::new("onboarding", [first, second]).expect_err("a refusal");
    assert_eq!(refused.code(), "duplicate_step");
    assert_eq!(refused, Refusal::DuplicateStep("collect".to_owned()));
}

/// A procedure with no steps describes nothing that can run.
#[test]
fn a_procedure_with_no_steps_is_refused() {
    let refused = Procedure::new("onboarding", []).expect_err("a refusal");
    assert_eq!(refused.code(), "no_steps");
    assert_eq!(refused, Refusal::NoSteps);
}

/// One hook name, one place in the plan: a repeated name in one stage, or across both, is refused.
#[test]
fn a_hook_declared_twice_is_refused() {
    let twice_in_pre = Step::new("collect")
        .expect("a declared step")
        .with_pre_hook(hook("authority", "scope"))
        .expect("a pre-hook")
        .with_pre_hook(hook("criteria", "scope"));
    assert_eq!(code(twice_in_pre), "duplicate_hook");

    let across_stages = Step::new("collect")
        .expect("a declared step")
        .with_pre_hook(hook("authority", "scope"))
        .expect("a pre-hook")
        .with_post_hook(hook("evidence", "scope"));
    assert_eq!(code(across_stages), "duplicate_hook");

    // The same hook name on two different steps is two hooks, and is allowed.
    let left = Step::new("collect")
        .expect("a declared step")
        .with_pre_hook(hook("authority", "scope"))
        .expect("a pre-hook");
    let right = Step::new("audit")
        .expect("a declared step")
        .with_pre_hook(hook("authority", "scope"))
        .expect("a pre-hook");
    let procedure = Procedure::new("onboarding", [left, right]).expect("a declaration");
    assert_eq!(procedure.steps().len(), 2);
}

/// One child, one invocation per step.
#[test]
fn a_repeated_child_is_refused() {
    let refused = Step::new("collect")
        .expect("a declared step")
        .with_child(Child::new("audit").expect("a child"))
        .expect("a child")
        .with_child(Child::new("audit").expect("a child"));
    assert_eq!(code(refused), "duplicate_child");
}

/// A name that is not a lowercase slug is refused, and the refusal names the field it came from.
#[test]
fn a_malformed_name_is_refused() {
    let cases: Vec<(Refusal, Result<(), Refusal>)> = vec![
        (
            Refusal::InvalidName {
                kind: "procedure id".to_owned(),
                name: "Onboarding".to_owned(),
            },
            Procedure::new("Onboarding", [Step::new("collect").expect("a step")]).map(|_| ()),
        ),
        (
            Refusal::InvalidName {
                kind: "step name".to_owned(),
                name: "-collect".to_owned(),
            },
            Step::new("-collect").map(|_| ()),
        ),
        (
            Refusal::InvalidName {
                kind: "role".to_owned(),
                name: "Authority".to_owned(),
            },
            Hook::new("Authority", "scope").map(|_| ()),
        ),
        (
            Refusal::InvalidName {
                kind: "hook name".to_owned(),
                name: "scope ".to_owned(),
            },
            Hook::new("authority", "scope ").map(|_| ()),
        ),
        (
            Refusal::InvalidName {
                kind: "child procedure".to_owned(),
                name: "audit!".to_owned(),
            },
            Child::new("audit!").map(|_| ()),
        ),
        (
            Refusal::EmptyField("procedure id".to_owned()),
            Procedure::new("   ", [Step::new("collect").expect("a step")]).map(|_| ()),
        ),
        (
            Refusal::EmptyField("step name".to_owned()),
            Step::new("").map(|_| ()),
        ),
    ];

    for (expected, result) in cases {
        match result {
            Ok(()) => panic!("expected {expected:?}"),
            Err(refusal) => assert_eq!(refusal, expected),
        }
    }
}

/// The plan is a view of the declaration, so two steps cannot be handed one plan by mistake.
#[test]
fn each_step_answers_its_own_plan() {
    let procedure = declaration();
    let collect: Plan<'_> = procedure.plan("collect").expect("a declared step");
    let audit = procedure.plan("audit").expect("a declared step");

    assert_ne!(collect.identity(), audit.identity());
    assert!(!collect.pre().is_empty());
    assert!(audit.pre().is_empty());
    assert!(audit.post().is_empty());
}
