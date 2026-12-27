//! A re-run after a partial landing finds the commit, the pull request and the comment already there.
//!
//! The reference's argument is its module docstring (landing.py L14-17): every step is idempotent, and a
//! re-run does not duplicate. That argument is only worth anything if it is executable, so this file
//! plans a landing, applies it to the fake views, plans again, and reads the second plan.

mod support;

use landing_evidence::{Evidence, Outcome, PlanKind, SkipReason, Step, Trail};
use support::{State, World, execute, policy, request, steps};

// covers landing.py L14-17 (the idempotency claim), L149-153 (a commit is made only when something is
// staged), L191-197 (an open pull request is reused) and L213-221 (a receipt is not stacked).
#[test]
fn a_second_plan_creates_no_commit_no_pull_request_and_no_comment() {
    let world = World::new(State::landing());
    let first = world.plan(&request(), &policy());
    assert_eq!(first.kind(), PlanKind::Landing);

    let mut trail = Trail::start(first);
    execute(&mut trail, &world);
    assert!(trail.outcome().is_complete_handoff());

    let after_first = world.state().clone();
    assert_eq!(after_first.comments.len(), 1);
    assert_eq!(after_first.pulls.len(), 1);
    assert_eq!(after_first.closures.len(), 1);

    let second = world.plan(&request(), &policy());

    assert!(
        !second
            .steps()
            .iter()
            .any(|step| matches!(step, Step::Commit { .. } | Step::CommitEmpty)),
        "the worktree is clean, so nothing is committed again"
    );
    assert!(
        !second
            .steps()
            .iter()
            .any(|step| matches!(step, Step::OpenPullRequest { .. })),
        "the pull request is found, not opened again"
    );
    assert!(
        !second
            .steps()
            .iter()
            .any(|step| matches!(step, Step::PostReceiptComment { .. })),
        "the receipt is recognised, not posted again"
    );
    assert!(matches!(
        second.pull_request_step(),
        Some(Step::ReusePullRequest { .. })
    ));
    assert_eq!(
        second.receipt_step(),
        Some(&Step::ReceiptCommentExists {
            marker: "[worker] branch story/48-landing-evidence".to_owned(),
        })
    );

    let mut again = Trail::start(second);
    execute(&mut again, &world);

    let after_second = world.state().clone();
    assert_eq!(
        after_second.commits, after_first.commits,
        "no second commit"
    );
    assert_eq!(
        after_second.pulls, after_first.pulls,
        "no second pull request"
    );
    assert_eq!(
        after_second.comments, after_first.comments,
        "no second receipt"
    );
    assert_eq!(
        after_second.closures.len(),
        2,
        "the closure is written again, with the same content"
    );
    assert_eq!(after_second.closures[0], after_second.closures[1]);
    assert_eq!(again.outcome(), trail.outcome());
    assert!(again.outcome().is_complete_handoff());
}

// covers landing.py L134-153 and L14-17: the tree the first plan committed is the tree the second plan
// finds clean, and the receipt the first plan posted is the marker the second plan looks for.
#[test]
fn a_second_plan_of_a_dirty_tree_finds_the_commit_already_made() {
    let world = World::new(
        State::landing()
            .nothing_ahead()
            .dirty(&["src/lib.rs", ".agent-run-1.log"]),
    );
    let first = world.plan(&request(), &policy());
    assert!(
        first
            .steps()
            .iter()
            .any(|step| matches!(step, Step::Commit { .. }))
    );

    let mut trail = Trail::start(first);
    execute(&mut trail, &world);
    assert!(trail.outcome().is_complete_handoff());
    assert_eq!(world.state().commits.len(), 1);

    let second = world.plan(&request(), &policy());
    assert_eq!(
        second.kind(),
        PlanKind::Landing,
        "the commit is still the work"
    );
    assert_eq!(second.commits_ahead(), 1, "the commit the first plan made");
    assert_eq!(steps(&second)[0], "clean-tree");
    assert!(matches!(
        second.pull_request_step(),
        Some(Step::ReusePullRequest { .. })
    ));
}

// covers landing.py L213-221 and the story's gotcha 4, in the other direction: a re-run whose comment
// list is unreadable does not post a second receipt, and says the receipt is unknown rather than absent.
#[test]
fn a_re_run_with_an_unreadable_comment_list_posts_nothing() {
    let world = World::new(State::landing());
    let first = world.plan(&request(), &policy());
    let mut trail = Trail::start(first);
    execute(&mut trail, &world);

    let unreadable = World {
        state: world.state.clone(),
        faults: support::Faults {
            comments: true,
            ..support::Faults::default()
        },
        base: "working".to_owned(),
    };
    let second = unreadable.plan(&request(), &policy());
    assert_eq!(
        second.receipt_step(),
        Some(&Step::SkipReceiptComment {
            reason: SkipReason::ReceiptUnknown,
            detail: "the comment list could not be read".to_owned(),
        })
    );

    let mut again = Trail::start(second);
    execute(&mut again, &unreadable);
    assert_eq!(world.state().comments.len(), 1, "still exactly one receipt");
    assert_eq!(
        again.outcome(),
        Outcome::HandedOff {
            pull_request: Evidence::Present,
            receipt: Evidence::Unknown,
        }
    );
}

// covers landing.py L174-177: a push that failed left the branch un-pushed, so a re-run pushes again
// and finishes the landing rather than starting it over.
#[test]
fn a_re_run_after_a_failed_push_pushes_and_lands() {
    let state = State::landing();
    let broken = World::new(state.clone()).failing(support::Faults {
        push: true,
        ..support::Faults::default()
    });
    let first = broken.plan(&request(), &policy());
    let mut trail = Trail::start(first);
    execute(&mut trail, &broken);
    assert!(!trail.outcome().landed());
    assert!(broken.state().pulls.is_empty());

    let fixed = World::new(state);
    let second = fixed.plan(&request(), &policy());
    assert!(second.push_step().is_some(), "the branch is pushed again");
    let mut again = Trail::start(second);
    execute(&mut again, &fixed);
    assert!(again.outcome().is_complete_handoff());
    assert_eq!(fixed.state().pulls.len(), 1);
}
