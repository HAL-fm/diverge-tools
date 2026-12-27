//! A run that produced nothing, and a run that produced nothing anybody could review.
//!
//! The rule under test is the reference's: a clean tree is an outcome, not a failure, and commits ahead
//! of base are the evidence of work. A branch existing is not evidence, because provisioning creates
//! branches. The second half of this file is the one place this port decides differently from the
//! reference, and it says so.

mod support;

use landing_evidence::{
    ClosureReason, ClosureTarget, Deviation, Outcome, PlanKind, SessionState, Step, Trail,
};
use support::{ClosureWrite, State, World, execute, policy, request, steps};

// covers landing.py L130-133: the branch and the dirty state are read, and an empty status is recorded
// as `clean-tree` rather than treated as anything but an outcome.
// covers landing.py L157-162: commits ahead of base are the evidence, and zero of them with a clean
// tree closes the session with the reason `no-change`.
#[test]
fn clean_tree_and_nothing_ahead_is_no_change() {
    let world = World::new(State::landing().nothing_ahead());
    let plan = world.plan(&request(), &policy());

    assert_eq!(plan.kind(), PlanKind::NoChange);
    assert_eq!(plan.commits_ahead(), 0);
    assert_eq!(
        steps(&plan),
        [
            "clean-tree",
            "close session (state done reason completed target no-change external-ref none)",
        ]
    );

    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    assert_eq!(trail.outcome(), Outcome::NoChange);
    assert_eq!(
        world.state().closures,
        [ClosureWrite {
            state: "done",
            reason: "completed",
            target: "no-change",
            external_ref: None,
        }]
    );
    // Nothing was pushed, no pull request was opened, and the story did not move.
    assert_eq!(world.state().pushes, 0);
    assert!(world.state().pulls.is_empty());
    assert_eq!(world.state().story_state.as_deref(), Some("Assigned"));
    assert!(trail.deviations().is_empty());
}

// covers landing.py L130-133 and L145-153: a tree holding only runtime artifacts records
// `commit-empty` rather than `clean-tree`, because the body may already have committed its work.
// covers landing.py L157-162 and the story's gotcha 3: with nothing ahead, such a tree does NOT take
// the reference's no-change path. This port takes it, and names the decision.
#[test]
fn a_tree_holding_only_runtime_artifacts_and_nothing_ahead_is_no_change() {
    let world = World::new(
        State::landing()
            .nothing_ahead()
            .dirty(&[".agent-run-1794.log", "CONTEXT.md"]),
    );
    let plan = world.plan(&request(), &policy());

    assert_eq!(plan.kind(), PlanKind::NoChange);
    assert!(!plan.changes().is_clean(), "the tree was not clean");
    assert!(plan.changes().real().is_empty());
    assert_eq!(
        plan.changes().artifacts().to_vec(),
        [".agent-run-1794.log".to_owned(), "CONTEXT.md".to_owned()],
        "artifacts are sorted, so two observers that saw them in either order agree"
    );
    // The staging the plan would have done is still listed, so a reader can see the tree was dirty.
    assert_eq!(
        steps(&plan),
        [
            "stage everything",
            "unstage runtime artifacts (.agent-run-1794.log, CONTEXT.md)",
            "commit-empty",
            "close session (state done reason completed target no-change external-ref none)",
        ]
    );
    assert_eq!(
        plan.deviations().to_vec(),
        vec![Deviation::RuntimeOnlyIsNoChange]
    );

    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    assert_eq!(trail.outcome(), Outcome::NoChange);
    assert_eq!(trail.outcome().label(), "no-change");
    assert!(
        !trail.outcome().landed(),
        "nothing landed, and nothing needed to"
    );
    assert_eq!(
        world.state().pushes,
        0,
        "no branch carrying only a log is pushed"
    );
    assert!(world.state().commits.is_empty(), "no commit is made");
    assert_eq!(world.state().closures.len(), 1);
}

// covers landing.py L157-162, read with the story's gotcha 3: the same tree with commits already ahead
// is a landing, and the empty commit is recorded rather than failing.
#[test]
fn a_tree_holding_only_runtime_artifacts_with_commits_ahead_still_lands() {
    let world =
        World::new(State::landing().dirty(&["CONTEXT.md", "__pycache__/gate.cpython-313.pyc"]));
    let plan = world.plan(&request(), &policy());

    assert_eq!(plan.kind(), PlanKind::Landing);
    assert_eq!(
        steps(&plan),
        [
            "stage everything",
            "unstage runtime artifacts (CONTEXT.md, __pycache__/gate.cpython-313.pyc)",
            "commit-empty",
            "push story/48-landing-evidence",
            "open pull request story/48-landing-evidence -> working",
            "post receipt [worker] branch story/48-landing-evidence",
            "close session (state handed-off reason handed-off target review external-ref from the pull request step)",
            "move story to review",
        ]
    );
    assert!(matches!(plan.steps()[2], Step::CommitEmpty));
    assert!(
        plan.deviations().is_empty(),
        "with work ahead there is nothing short of a plain landing"
    );
}

// covers landing.py L130-133 and L145: the commit message is `{story}: {subject}`, and a subject the
// ledger did not have falls back to the story identifier.
#[test]
fn the_commit_message_is_the_story_and_its_subject() {
    let world = World::new(State::landing().dirty(&["src/lib.rs"]));
    let plan = world.plan(&request(), &policy());
    assert_eq!(
        plan.steps()[1],
        Step::Commit {
            message: "48: landing evidence".to_owned(),
            paths: vec!["src/lib.rs".to_owned()],
        }
    );

    let absent = World::new(State::landing().dirty(&["src/lib.rs"]).story_absent());
    let plan = absent.plan(&request(), &policy());
    assert_eq!(
        plan.steps()[1],
        Step::Commit {
            message: "48: 48".to_owned(),
            paths: vec!["src/lib.rs".to_owned()],
        },
        "the subject falls back to the story identifier, and the message is not empty"
    );
}

// covers landing.py L232-262: the closure carries a state, a reason and a target, and `no-change` is a
// target rather than a reason -- it is not a member of the ledger's reason enum.
#[test]
fn the_no_change_closure_separates_the_reason_from_the_target() {
    let world = World::new(State::landing().nothing_ahead());
    let plan = world.plan(&request(), &policy());
    let closure = plan.closure().expect("a no-change plan closes the session");

    assert_eq!(closure.state, SessionState::Done);
    assert_eq!(closure.reason, ClosureReason::Completed);
    assert_eq!(closure.target, ClosureTarget::NoChange);
    assert_ne!(closure.reason.as_str(), closure.target.as_str());
    assert_eq!(closure.reason.as_str(), "completed");
    assert_eq!(closure.target.as_str(), "no-change");
}
