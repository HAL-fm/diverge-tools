//! A landing that happened, and the four ways it can be short of a completed hand-off.
//!
//! The reference's landing is one function with six side effects in a row (landing.py L118-188). This
//! file walks the same row as a plan: the worktree step, the push, the pull request, the receipt, the
//! closure, the story move -- and then the four things that can go wrong in it, each of which the
//! reference either swallows or reports as success.

mod support;

use landing_evidence::{
    Deviation, Evidence, Outcome, PlanKind, SkipReason, Stage, Step, StepStatus, Trail,
};
use support::{ClosureWrite, Faults, State, World, execute, policy, request, steps};

// covers landing.py L130-133 (a clean tree is recorded) and L164-187: push, pull request, comment,
// close, story to review -- in that order.
#[test]
fn a_clean_tree_with_commits_ahead_lands() {
    let world = World::new(State::landing());
    let plan = world.plan(&request(), &policy());

    assert_eq!(plan.kind(), PlanKind::Landing);
    assert_eq!(plan.commits_ahead(), 2);
    assert_eq!(
        plan.commit_log(),
        [
            "b2 landing-evidence: the plan and its trail",
            "a1 landing-evidence: observations and seams",
        ]
    );
    assert_eq!(
        steps(&plan),
        [
            "clean-tree",
            "push story/48-landing-evidence",
            "open pull request story/48-landing-evidence -> working",
            "post receipt [worker] branch story/48-landing-evidence",
            "close session (state handed-off reason handed-off target review external-ref from the pull request step)",
            "move story to review",
        ]
    );

    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    let outcome = trail.outcome();
    assert_eq!(
        outcome,
        Outcome::HandedOff {
            pull_request: Evidence::Present,
            receipt: Evidence::Present,
        }
    );
    assert_eq!(outcome.label(), "handed-off");
    assert!(outcome.landed());
    assert!(outcome.is_complete_handoff());
    assert!(trail.story_moved());
    assert!(trail.deviations().is_empty());

    let state = world.state();
    assert_eq!(state.pushes, 1);
    assert!(state.commits.is_empty(), "the tree was clean: no commit");
    assert_eq!(state.comments.len(), 1);
    let address = state.pulls["story/48-landing-evidence"].clone();
    assert_eq!(
        state.closures,
        [ClosureWrite {
            state: "handed-off",
            reason: "handed-off",
            target: "review",
            external_ref: Some(address),
        }],
        "the closure carries the pull request the step produced"
    );
    assert_eq!(state.story_state.as_deref(), Some("Review"));
}

// covers landing.py L134-151: a dirty tree is staged, the runtime artifacts are unstaged, and what is
// left is committed with the body's own message.
#[test]
fn a_dirty_tree_with_real_changes_commits_and_then_lands() {
    let world = World::new(State::landing().nothing_ahead().dirty(&[
        "crates/x/src/lib.rs",
        "README.md",
        ".agent-run-7.log",
    ]));
    let plan = world.plan(&request(), &policy());

    assert_eq!(
        plan.kind(),
        PlanKind::Landing,
        "the commit itself is the work"
    );
    assert_eq!(
        steps(&plan)[..3],
        [
            "stage everything",
            "unstage runtime artifacts (.agent-run-7.log)",
            "commit \"48: landing evidence\" (2 paths)",
        ]
    );
    assert_eq!(
        plan.steps()[2],
        Step::Commit {
            message: "48: landing evidence".to_owned(),
            paths: vec!["README.md".to_owned(), "crates/x/src/lib.rs".to_owned()],
        }
    );

    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    assert!(trail.outcome().is_complete_handoff());
    let state = world.state();
    assert_eq!(state.commits, ["48: landing evidence"]);
    assert_eq!(state.pushes, 1);
    assert!(state.comments[0].contains("commits 1"));
}

// covers landing.py L191-204: an open pull request whose head is the branch is reused rather than
// opened again.
#[test]
fn a_pull_request_already_open_is_reused() {
    let address = "https://forge.example/story/pull/3";
    let world = World::new(State::landing().pull_request_open(address));
    let plan = world.plan(&request(), &policy());

    assert_eq!(
        plan.pull_request_step(),
        Some(&Step::ReusePullRequest {
            reference: address.to_owned(),
        })
    );
    assert_eq!(
        plan.closure().expect("a landing closes").external_ref,
        landing_evidence::ExternalRef::Known(address.to_owned()),
        "the plan already holds the address, so the closure carries it rather than looking it up"
    );

    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    assert!(trail.outcome().is_complete_handoff());
    let state = world.state();
    assert_eq!(state.pulls.len(), 1, "no second pull request");
    assert_eq!(
        state.closures[0].external_ref.as_deref(),
        Some(address),
        "the closure names the pull request that was already there"
    );
}

// covers landing.py L207-229: a comment containing the agent marker and the branch means the receipt is
// not posted twice.
#[test]
fn a_receipt_already_on_the_story_is_skipped() {
    let world =
        World::new(State::landing().receipt_posted(
            "[worker] branch story/48-landing-evidence | commits 2 | pull request x",
        ));
    let plan = world.plan(&request(), &policy());

    assert_eq!(
        plan.receipt_step(),
        Some(&Step::ReceiptCommentExists {
            marker: "[worker] branch story/48-landing-evidence".to_owned(),
        })
    );

    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    assert!(trail.outcome().is_complete_handoff());
    assert_eq!(world.state().comments.len(), 1, "one receipt, not two");
}

// covers landing.py L164-177: a push that fails returns before the pull request, the comment and the
// closure. The trail makes that structural: nothing after the push can be reported.
#[test]
fn a_push_failure_stops_before_the_pull_request_the_receipt_and_the_closure() {
    let world = World::new(State::landing()).failing(Faults {
        push: true,
        ..Faults::default()
    });
    let plan = world.plan(&request(), &policy());
    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    assert_eq!(
        trail.outcome(),
        Outcome::Stopped {
            at: Stage::Push,
            detail: "the forge refused the push".to_owned(),
        }
    );
    assert!(trail.is_halted());
    assert_eq!(
        trail.results().len(),
        2,
        "the tree, then the push: nothing else"
    );
    assert_eq!(
        trail
            .unreported()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        [
            "open pull request story/48-landing-evidence -> working",
            "post receipt [worker] branch story/48-landing-evidence",
            "close session (state handed-off reason handed-off target review external-ref from the pull request step)",
            "move story to review",
        ]
    );
    // An executor that reports a step anyway is refused, not silently accepted.
    assert_eq!(
        trail.advance(StepStatus::done()),
        Err(landing_evidence::Refusal::Halted { at: Stage::Push })
    );

    let state = world.state();
    assert!(state.pulls.is_empty());
    assert!(state.comments.is_empty());
    assert!(state.closures.is_empty());
    assert_eq!(state.story_state.as_deref(), Some("Assigned"));
    assert!(!trail.outcome().landed());
}

// covers landing.py L232-251: the closure is checked, and a refused closure leaves the session running
// and the story where it was. The reference returns before the story move, and so does this plan.
#[test]
fn a_close_failure_is_reported_and_the_story_is_not_moved() {
    let world = World::new(State::landing()).failing(Faults {
        close: true,
        ..Faults::default()
    });
    let plan = world.plan(&request(), &policy());
    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    assert_eq!(
        trail.outcome(),
        Outcome::CloseRefused {
            detail: "the closure reason was refused by the session".to_owned(),
        }
    );
    assert_eq!(trail.outcome().label(), "close-refused");
    assert!(!trail.outcome().landed());
    assert!(!trail.story_moved());
    assert_eq!(
        trail
            .unreported()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["move story to review"]
    );

    let state = world.state();
    assert!(state.closures.is_empty(), "the write was refused");
    assert_eq!(state.story_state.as_deref(), Some("Assigned"));
    assert_eq!(
        state.comments.len(),
        1,
        "the receipt was posted before the closure"
    );
}

// covers landing.py L179-187 and the story's gotcha 2: the reference opens a pull request, and when the
// open fails it still comments, still closes as handed off, and reports `landed` true. That landing is
// kept, and it does not get to call itself a completed hand-off.
#[test]
fn a_failed_pull_request_open_still_lands_and_is_not_a_completed_handoff() {
    let world = World::new(State::landing()).failing(Faults {
        open_pull_request: true,
        ..Faults::default()
    });
    let plan = world.plan(&request(), &policy());
    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    let outcome = trail.outcome();
    assert_eq!(
        outcome,
        Outcome::HandedOff {
            pull_request: Evidence::Absent,
            receipt: Evidence::Present,
        }
    );
    assert_eq!(outcome.label(), "handed-off-without-pull-request");
    assert!(
        outcome.landed(),
        "the reference's `landed` is true here, and so is this"
    );
    assert!(
        !outcome.is_complete_handoff(),
        "a hand-off with nothing to review is not completed"
    );
    assert_eq!(
        trail.deviations(),
        [Deviation::PullRequestAbsent {
            detail: "the forge answered 422 for the pull request".to_owned(),
        }]
    );

    let state = world.state();
    assert_eq!(state.comments.len(), 1, "the receipt is still posted");
    assert_eq!(state.closures.len(), 1, "the session is still closed");
    assert_eq!(
        state.closures[0].external_ref, None,
        "no address was produced, so the closure carries none"
    );
    assert_eq!(state.closures[0].target, "review");
    assert_eq!(state.story_state.as_deref(), Some("Review"));
}

// covers landing.py L207-221 and the story's gotcha 4: the reference posts the receipt when its comment
// read fails. An unreadable list is unknown, not absent, so nothing is posted and the landing says it
// has no receipt rather than claiming one.
#[test]
fn an_unreadable_comment_list_is_unknown_and_is_not_posted_over() {
    let world = World::new(State::landing()).failing(Faults {
        comments: true,
        ..Faults::default()
    });
    let plan = world.plan(&request(), &policy());

    assert_eq!(
        plan.receipt_step(),
        Some(&Step::SkipReceiptComment {
            reason: SkipReason::ReceiptUnknown,
            detail: "the comment list could not be read".to_owned(),
        })
    );

    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    let outcome = trail.outcome();
    assert_eq!(
        outcome,
        Outcome::HandedOff {
            pull_request: Evidence::Present,
            receipt: Evidence::Unknown,
        }
    );
    assert_eq!(outcome.label(), "handed-off-with-unknown-receipt");
    assert!(!outcome.is_complete_handoff());
    assert_eq!(
        trail.deviations(),
        [Deviation::ReceiptUnknown {
            detail: "the comment list could not be read".to_owned(),
        }]
    );
    assert!(world.state().comments.is_empty(), "nothing was posted");
    assert_eq!(world.state().closures.len(), 1, "the session still closed");
}

// covers landing.py L208-211 and L247-251, and the story's gotcha 5: a story the ledger has not got
// skips the comment -- `comment-no-task` -- and the landing still closes. The skip is a step, and the
// missing story move is visible as the absence of a step.
#[test]
fn a_story_the_ledger_has_not_got_skips_the_receipt_and_still_closes() {
    let world = World::new(State::landing().story_absent());
    let plan = world.plan(&request(), &policy());

    assert_eq!(
        plan.receipt_step(),
        Some(&Step::SkipReceiptComment {
            reason: SkipReason::NoStory,
            detail: "the ledger answered that the story is not there".to_owned(),
        })
    );
    assert!(
        !plan
            .steps()
            .iter()
            .any(|step| matches!(step, Step::MoveStoryToReview)),
        "the reference looks the story up again for the move and skips the move when there is none"
    );

    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    let outcome = trail.outcome();
    assert_eq!(
        outcome,
        Outcome::HandedOff {
            pull_request: Evidence::Present,
            receipt: Evidence::Absent,
        }
    );
    assert!(outcome.landed());
    assert!(!outcome.is_complete_handoff());
    assert_eq!(
        trail.deviations(),
        [Deviation::ReceiptAbsent {
            reason: SkipReason::NoStory,
        }]
    );
    assert!(world.state().comments.is_empty());
    assert_eq!(world.state().closures.len(), 1);
}

// covers landing.py L107-116: the base is the preferred branch when it exists, the fallback when it
// does not, and the caller's own when it names one.
#[test]
fn the_base_is_the_preferred_branch_then_the_fallback_then_the_callers() {
    let world = World::new(State::landing());
    assert_eq!(world.plan(&request(), &policy()).base(), "working");

    let mut no_working = State::landing();
    no_working.branches = vec!["main".to_owned()];
    no_working.ahead.insert("main".to_owned(), 3);
    let plan = World::new(no_working).plan(&request(), &policy());
    assert_eq!(plan.base(), "main");
    assert_eq!(plan.commits_ahead(), 3);

    let named = world.plan(&request().with_base("release"), &policy());
    assert_eq!(named.base(), "release");
    assert!(
        named.base_confirmed(),
        "a base the caller named is the caller's decision and is not re-checked"
    );
}

// covers landing.py L114-115 and the story's gotcha 1: a forge that cannot answer is not a forge that
// said no. The fallback is used, and the plan says the base was never confirmed.
#[test]
fn an_unconfirmable_base_is_named_rather_than_assumed() {
    let world = World::new(State::landing()).failing(Faults {
        base_check: true,
        ..Faults::default()
    });
    let plan = world.plan(&request(), &policy());

    assert_eq!(plan.base(), "main");
    assert!(!plan.base_confirmed());
    assert_eq!(
        plan.deviations().to_vec(),
        vec![Deviation::BaseUnconfirmed {
            branch: "working".to_owned(),
            detail: "the forge could not say whether the preferred branch exists".to_owned(),
        }]
    );
}

// covers landing.py L222-224: the receipt names the pull request address when the landing already holds
// one, and a plan that opens the pull request itself cannot name an address it has not been told. The
// address still reaches the story, through the closure's external reference.
#[test]
fn the_receipt_names_the_address_the_plan_already_holds_and_no_more() {
    let fresh = World::new(State::landing()).plan(&request(), &policy());
    let policy = policy();
    assert!(
        policy.style.receipt_body.uses("pull_request"),
        "the default receipt body names the address when there is one"
    );
    match fresh.receipt_step() {
        Some(Step::PostReceiptComment { body, .. }) => {
            assert!(body.contains("commits 2"));
            assert!(
                !body.contains("pull request"),
                "nothing to name yet: this plan opens it"
            );
        }
        other => panic!("a fresh landing posts a receipt, got {other:?}"),
    }

    let known =
        World::new(State::landing().pull_request_open("https://forge.example/story/pull/3"))
            .plan(&request(), &policy);
    match known.receipt_step() {
        Some(Step::PostReceiptComment { body, .. }) => assert!(
            body.contains("| pull request https://forge.example/story/pull/3"),
            "the address the plan holds is named: {body}"
        ),
        other => panic!("a reused pull request still posts a receipt, got {other:?}"),
    }
}

// covers landing.py L183-185 and L222-224: the commit log is fetched and passed to the receipt, where
// the reference never renders it. This port keeps the log as evidence and does not put it in the text.
#[test]
fn the_commit_log_is_evidence_and_not_receipt_text() {
    let world = World::new(State::landing());
    let plan = world.plan(&request(), &policy());
    let mut trail = Trail::start(plan);
    execute(&mut trail, &world);

    let receipt = &world.state().comments[0];
    assert!(receipt.starts_with("[worker] branch story/48-landing-evidence | commits 2"));
    assert!(
        !receipt.contains("a1 landing-evidence: observations and seams"),
        "the log is on the plan, not in the receipt"
    );
    assert_eq!(trail.plan().commit_log().len(), 2);
}

// covers landing.py L157-158: a branch that exists with nothing on it is not evidence of work. The
// branch is provisioned, so this run lands as no-change even though the forge shows the branch.
#[test]
fn an_existing_branch_is_not_evidence_of_work() {
    let mut state = State::landing().nothing_ahead();
    state.branches.push("story/48-landing-evidence".to_owned());
    let world = World::new(state);
    let plan = world.plan(&request(), &policy());

    assert!(
        world
            .state()
            .branches
            .iter()
            .any(|branch| branch == "story/48-landing-evidence"),
        "the branch is provisioned and visible"
    );
    assert_eq!(plan.kind(), PlanKind::NoChange);
    assert!(plan.push_step().is_none());
}
