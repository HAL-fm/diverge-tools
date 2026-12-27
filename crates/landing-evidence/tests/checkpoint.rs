//! A turn that ran out of time is not a turn that did nothing.
//!
//! The reference's checkpoint (landing.py L273-309) commits what is in the tree, records the short sha
//! on the session, and pushes, so a timeout costs a turn and never the edits. A clean tree commits
//! nothing at all.

mod support;

use landing_evidence::{Deviation, Outcome, PlanKind, Step, Trail};
use support::{Faults, State, World, execute, policy, request, steps};

// covers landing.py L286-289: the branch is read, and a clean tree checkpoints nothing and returns.
#[test]
fn a_checkpoint_on_a_clean_tree_does_nothing() {
    let world = World::new(State::landing());
    let plan = world.plan_checkpoint(&request(), &policy());

    assert_eq!(plan.kind(), PlanKind::Checkpoint);
    assert_eq!(steps(&plan), ["clean-tree"]);
    assert_eq!(plan.steps()[0], Step::CleanTree);

    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    assert_eq!(trail.outcome(), Outcome::NothingToCheckpoint);
    assert_eq!(trail.outcome().label(), "nothing-to-checkpoint");
    let state = world.state();
    assert!(state.commits.is_empty());
    assert_eq!(state.pushes, 0);
    assert_eq!(state.checkpoint, None);
}

// covers landing.py L290-308: the tree is staged, the context file and the run logs are left out, the
// commit is made, the short sha is read and recorded on the session, and the branch is pushed.
#[test]
fn a_checkpoint_on_a_dirty_tree_commits_records_the_sha_and_pushes() {
    let world =
        World::new(State::landing().dirty(&["src/lib.rs", "CONTEXT.md", ".agent-run-1794.log"]));
    let plan = world.plan_checkpoint(&request(), &policy());

    assert_eq!(
        steps(&plan),
        [
            "stage everything",
            "unstage runtime artifacts (.agent-run-1794.log, CONTEXT.md)",
            "commit \"48: checkpoint (turn ended early)\" (1 paths)",
            "record checkpoint on 48",
            "push story/48-landing-evidence",
        ]
    );
    assert!(matches!(plan.steps()[3], Step::RecordCheckpoint { .. }));

    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    assert_eq!(
        trail.outcome(),
        Outcome::Checkpointed {
            sha: Some("c0ffee1".to_owned()),
        }
    );
    assert_eq!(trail.outcome().label(), "checkpointed");
    assert_eq!(trail.checkpoint_sha().as_deref(), Some("c0ffee1"));
    assert!(!trail.outcome().landed(), "a checkpoint is not a landing");

    let state = world.state();
    assert_eq!(state.commits, ["48: checkpoint (turn ended early)"]);
    assert_eq!(state.checkpoint.as_deref(), Some("c0ffee1"));
    assert_eq!(
        state.pushes, 1,
        "the commit is pushed, or it is not durable"
    );
    assert!(
        !state.staging.iter().any(|path| path.ends_with(".log")),
        "the run log is not staged, so it is not committed"
    );
}

// covers landing.py L290 and the story's gotcha 7: the checkpoint's list is narrower than the landing's.
// A bytecode cache is committed by a checkpoint, exactly as the reference commits it.
#[test]
fn a_checkpoint_commits_a_bytecode_cache_the_landing_would_have_left_out() {
    let paths = ["__pycache__/gate.cpython-313.pyc", "src/lib.rs"];
    let state = State::landing().dirty(&paths);

    let landing = World::new(state.clone()).plan(&request(), &policy());
    assert_eq!(
        landing.steps()[1],
        Step::UnstageRuntimeArtifacts {
            paths: vec!["__pycache__/gate.cpython-313.pyc".to_owned()],
        }
    );

    let checkpoint = World::new(state).plan_checkpoint(&request(), &policy());
    assert!(
        !checkpoint
            .steps()
            .iter()
            .any(|step| matches!(step, Step::UnstageRuntimeArtifacts { .. })),
        "the checkpoint list holds no bytecode cache, so nothing is unstaged"
    );
    assert!(matches!(checkpoint.steps()[1], Step::Commit { .. }));
}

// covers landing.py L295-299: recording the sha on the session is best effort and the push happens
// regardless, because the commit is the fact and the row is a convenience.
#[test]
fn a_checkpoint_whose_sha_cannot_be_recorded_still_pushes_and_says_so() {
    let world = World::new(State::landing().dirty(&["src/lib.rs"])).failing(Faults {
        checkpoint_record: true,
        ..Faults::default()
    });
    let plan = world.plan_checkpoint(&request(), &policy());
    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    assert_eq!(
        trail.outcome(),
        Outcome::Checkpointed { sha: None },
        "the commit is the checkpoint; only the row is missing"
    );
    assert!(!trail.story_moved());
    assert_eq!(trail.deviations(), [Deviation::CheckpointUnrecorded]);
    let state = world.state();
    assert_eq!(state.commits.len(), 1, "the commit is made");
    assert_eq!(state.pushes, 1, "the push still happens");
    assert_eq!(state.checkpoint, None);
}

// covers landing.py L302-308: a checkpoint whose push fails reports the failure and stops there.
#[test]
fn a_checkpoint_whose_push_fails_stops_and_names_the_push() {
    let world = World::new(State::landing().dirty(&["src/lib.rs"])).failing(Faults {
        push: true,
        ..Faults::default()
    });
    let plan = world.plan_checkpoint(&request(), &policy());
    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    assert_eq!(
        trail.outcome(),
        Outcome::Stopped {
            at: landing_evidence::Stage::Push,
            detail: "the forge refused the push".to_owned(),
        }
    );
    assert_eq!(
        world.state().commits.len(),
        1,
        "the edits are committed before the push"
    );
}

// covers landing.py L287-291 read with the story's gotcha 3: a tree holding only runtime state has
// nothing to make durable, and the reference's unconditional commit would be refused underneath it.
#[test]
fn a_checkpoint_of_nothing_but_runtime_state_records_nothing() {
    let world = World::new(State::landing().dirty(&["CONTEXT.md", ".agent-run-1794.log"]));
    let plan = world.plan_checkpoint(&request(), &policy());

    assert_eq!(
        steps(&plan),
        [
            "stage everything",
            "unstage runtime artifacts (.agent-run-1794.log, CONTEXT.md)",
            "commit-empty",
        ]
    );

    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);
    assert_eq!(trail.outcome(), Outcome::NothingToCheckpoint);
    assert!(world.state().commits.is_empty());
    assert_eq!(world.state().pushes, 0);
}
