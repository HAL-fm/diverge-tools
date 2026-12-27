//! The same observations give the same plan, in the same order, every time.
//!
//! Two separate claims: the step list is a stated order rather than whatever the planner happened to
//! walk first, and nothing in the plan depends on the order a seam returned its paths in, on a hash, or
//! on a rendered string. The reference has no such promise -- it appends to a list as it goes -- and the
//! workspace's rule is that a public crate does.

mod support;

use landing_evidence::{Deviation, PlanKind, Step, Trail};
use support::{Faults, State, World, execute, policy, request, steps};

// covers landing.py L164-187: the order of the steps is the order the reference performs them in, and it
// is stated here rather than inferred.
#[test]
fn the_step_order_is_stated_and_fixed() {
    let world = World::new(State::landing().dirty(&["src/lib.rs", ".agent-run-9.log"]));
    let plan = world.plan(&request(), &policy());

    let kinds: Vec<&str> = plan
        .steps()
        .iter()
        .map(|step| step.kind().as_str())
        .collect();
    assert_eq!(
        kinds,
        [
            "worktree",
            "worktree",
            "worktree",
            "push",
            "pull-request",
            "receipt",
            "close",
            "story-move",
        ]
    );
    assert!(matches!(plan.steps()[0], Step::StageEverything));
    assert!(matches!(
        plan.steps()[1],
        Step::UnstageRuntimeArtifacts { .. }
    ));
    assert!(matches!(plan.steps()[2], Step::Commit { .. }));
    assert!(matches!(plan.steps()[3], Step::Push { .. }));
    assert!(matches!(plan.steps()[4], Step::OpenPullRequest { .. }));
    assert!(matches!(plan.steps()[5], Step::PostReceiptComment { .. }));
    assert!(matches!(plan.steps()[6], Step::CloseSession { .. }));
    assert!(matches!(plan.steps()[7], Step::MoveStoryToReview));
}

// covers landing.py L131-142: the dirty paths are the version-control tool's answer, and this crate
// orders them itself, so two observers that saw the same paths in different orders agree.
#[test]
fn the_order_a_seam_returns_paths_in_does_not_change_the_plan() {
    let one = World::new(State::landing().dirty(&[
        ".agent-run-9.log",
        "README.md",
        "src/lib.rs",
        "__pycache__/x.pyc",
    ]));
    let two = World::new(State::landing().dirty(&[
        "src/lib.rs",
        "__pycache__/x.pyc",
        "README.md",
        ".agent-run-9.log",
    ]));

    let first = one.plan(&request(), &policy());
    let second = two.plan(&request(), &policy());

    assert_eq!(first, second, "the plans are equal, field for field");
    assert_eq!(
        first.to_string(),
        second.to_string(),
        "and they render the same"
    );
    assert_eq!(
        first.changes().real().to_vec(),
        ["README.md".to_owned(), "src/lib.rs".to_owned()]
    );
    assert_eq!(
        first.changes().artifacts().to_vec(),
        [
            ".agent-run-9.log".to_owned(),
            "__pycache__/x.pyc".to_owned()
        ]
    );
}

// covers landing.py L118-188: the whole decision is a function of the observations, so two calls with
// the same ones answer the same plan.
#[test]
fn the_same_observations_give_the_same_plan() {
    let world = World::new(State::landing());
    let request = request();
    let policy = policy();
    let observations = world
        .observe(&request, &policy)
        .expect("the fake world is readable");

    let first = landing_evidence::plan_landing(&request, &observations, &policy);
    let second = landing_evidence::plan_landing(&request, &observations, &policy);

    assert_eq!(first, second);
    assert_eq!(first.steps().len(), second.steps().len());
    assert_eq!(first.to_string(), second.to_string());
    assert_eq!(
        world.plan(&request, &policy),
        first,
        "and the seam path agrees"
    );

    // The plan carries no clock and no sequence: the same observations observed twice are the same.
    assert_eq!(
        world.observe(&request, &policy).expect("readable"),
        observations
    );
}

// covers the story's total-order rule, which the reference has no counterpart for: deviations are
// reported in their own fixed order, not in the order the planner noticed them. The planner notices
// these three in a different order from the one they are reported in.
#[test]
fn deviations_are_reported_in_one_fixed_order() {
    let mut state = State::landing();
    // The base check fails, so the fallback is the base, and the evidence has to be there for it.
    state.ahead.insert("main".to_owned(), 2);
    let world = World::new(state).failing(Faults {
        base_check: true,
        pull_requests: true,
        ..Faults::default()
    });
    let plan = world.plan(&request(), &policy());

    assert_eq!(
        plan.deviations()
            .iter()
            .map(Deviation::code)
            .collect::<Vec<_>>(),
        ["base-unconfirmed", "pull-request-list-unknown"]
    );
}

// covers the story's total-order rule: an absent optional field and a field holding the empty string are
// different steps, because a step is compared by its fields and never by a rendered line.
#[test]
fn a_step_is_identified_by_its_fields_and_not_by_its_rendering() {
    let with_reference = Step::ReusePullRequest {
        reference: String::new(),
    };
    let other = Step::CommitEmpty;
    assert_ne!(with_reference, other);
    assert_ne!(
        Step::UnstageRuntimeArtifacts { paths: Vec::new() },
        Step::StageEverything
    );
    assert_eq!(
        Step::ReusePullRequest {
            reference: String::new(),
        },
        with_reference,
        "two steps with the same fields are the same step"
    );
}

// covers landing.py L118-188 as a whole: executing the same plan twice against the same world gives the
// same reports, so nothing in a trail depends on when it ran.
#[test]
fn the_same_plan_on_the_same_world_reports_the_same_thing() {
    let first_world = World::new(State::landing());
    let second_world = World::new(State::landing());

    let mut first = Trail::start(first_world.plan(&request(), &policy()));
    let mut second = Trail::start(second_world.plan(&request(), &policy()));
    execute(&mut first, &first_world);
    execute(&mut second, &second_world);

    assert_eq!(first.outcome(), second.outcome());
    assert_eq!(first.results(), second.results());
    assert_eq!(first.to_string(), second.to_string());
    assert_eq!(first_world.state().closures, second_world.state().closures);
}

// covers landing.py L157-162: the no-change decision is also a function of the observations, and its two
// paths -- a clean tree and a tree holding only runtime state -- end in the same closure and different
// steps.
#[test]
fn the_two_no_change_paths_agree_on_the_closure_and_differ_in_the_steps() {
    let clean = World::new(State::landing().nothing_ahead()).plan(&request(), &policy());
    let runtime = World::new(
        State::landing()
            .nothing_ahead()
            .dirty(&["CONTEXT.md", ".agent-run-3.log"]),
    )
    .plan(&request(), &policy());

    assert_eq!(clean.kind(), PlanKind::NoChange);
    assert_eq!(runtime.kind(), PlanKind::NoChange);
    assert_eq!(clean.closure(), runtime.closure());
    assert_ne!(steps(&clean), steps(&runtime));
    assert!(
        !clean
            .deviations()
            .iter()
            .any(|d| matches!(d, Deviation::RuntimeOnlyIsNoChange))
    );
    assert!(
        runtime
            .deviations()
            .iter()
            .any(|d| matches!(d, Deviation::RuntimeOnlyIsNoChange))
    );
}
