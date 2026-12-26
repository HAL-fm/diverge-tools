//! A submission: one post, one outcome per target, one status derived from those outcomes.
//!
//! The status table is tested as a table, because the claim is that the four states are total and
//! each of them is reachable - not that one example of each works.

use naming_profile::Profile;
use post_model::{
    ContentAddress, Contract, Error, Post, PostKind, Rules, Status, Submission, TargetResult,
    TargetState, aggregate_status,
};

const AT: &str = "2026-12-26T10:00:00Z";

fn rules() -> Rules {
    Rules::new(
        Profile::default_profile_for_estate("example").expect("an estate name"),
        Contract::default(),
    )
    .expect("the default profile declares subject")
}

fn post() -> Post {
    Post::new(
        &rules(),
        "forum.example",
        "abc123",
        PostKind::Announcement,
        "A canonical post.",
        AT,
    )
    .expect("a well-formed post")
}

fn channel(source: &str, id: &str) -> String {
    format!("urn:example:{source}:channel:{id}")
}

fn accepted(id: &str) -> TargetResult {
    TargetResult::succeeded(channel("chat.example", id), format!("receipt-{id}"), AT)
}

fn refused(id: &str) -> TargetResult {
    TargetResult::failed(channel("chat.example", id), "the target refused it", AT)
}

fn waiting(id: &str) -> TargetResult {
    TargetResult::not_attempted(channel("feed.example", id))
}

fn code<T>(result: Result<T, Error>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(error) => error.code(),
    }
}

// Every state of the aggregate, and the rules that make it total.
#[test]
fn every_aggregate_state_is_reachable() {
    let cases: Vec<(Vec<TargetResult>, Status)> = vec![
        (Vec::new(), Status::Pending),
        (vec![waiting("a")], Status::Pending),
        (vec![waiting("a"), waiting("b")], Status::Pending),
        (vec![accepted("a")], Status::Posted),
        (vec![accepted("a"), accepted("b")], Status::Posted),
        (vec![accepted("a"), refused("b")], Status::Partial),
        (vec![accepted("a"), waiting("b")], Status::Partial),
        (vec![refused("a")], Status::Failed),
        (vec![refused("a"), refused("b")], Status::Failed),
        (vec![refused("a"), waiting("b")], Status::Failed),
    ];
    let mut seen: Vec<&'static str> = Vec::new();
    for (results, expected) in cases {
        let states: Vec<&'static str> =
            results.iter().map(|result| result.state.as_str()).collect();
        assert_eq!(
            aggregate_status(&results),
            expected,
            "results {:?} should aggregate to {:?}",
            states,
            expected.as_str()
        );
        if !seen.contains(&expected.as_str()) {
            seen.push(expected.as_str());
        }
    }
    seen.sort_unstable();
    assert_eq!(seen, vec!["failed", "partial", "pending", "posted"]);
}

#[test]
fn the_status_spellings_are_the_wire_values() {
    assert_eq!(Status::Pending.as_str(), "pending");
    assert_eq!(Status::Partial.as_str(), "partial");
    assert_eq!(Status::Posted.as_str(), "posted");
    assert_eq!(Status::Failed.as_str(), "failed");
    for status in Status::ALL {
        assert_eq!(Status::parse(status.as_str()), Ok(status));
        assert_eq!(
            serde_json::to_string(&status).expect("it serialises"),
            format!("\"{}\"", status.as_str())
        );
    }
    assert_eq!(code(Status::parse("done")), "unknown_status");
    assert_eq!(Status::Pending.to_string(), "pending");
}

#[test]
fn the_target_state_spellings_are_the_wire_values() {
    for state in TargetState::ALL {
        assert_eq!(TargetState::parse(state.as_str()), Ok(state));
        assert_eq!(
            serde_json::to_string(&state).expect("it serialises"),
            format!("\"{}\"", state.as_str())
        );
    }
    assert_eq!(
        TargetState::parse("not_attempted"),
        Ok(TargetState::NotAttempted)
    );
    assert_eq!(TargetState::parse("succeeded"), Ok(TargetState::Succeeded));
    assert_eq!(TargetState::parse("failed"), Ok(TargetState::Failed));
    assert_eq!(code(TargetState::parse("skipped")), "unknown_state");
    assert_eq!(TargetState::NotAttempted.to_string(), "not_attempted");
    assert!(!TargetState::NotAttempted.is_attempted());
    assert!(TargetState::Failed.is_attempted());
}

#[test]
fn a_submission_binds_a_post_to_its_results() {
    let rules = rules();
    let submission =
        Submission::new(&rules, post(), vec![accepted("a"), refused("b")]).expect("a submission");
    assert_eq!(submission.status, Status::Partial);
    assert_eq!(submission.aggregate_status(), Status::Partial);
    assert_eq!(submission.schema, "post-model.submission/v0");
    assert_eq!(submission.post.dedupe_key(), "forum.example:abc123");
    assert_eq!(submission.targets.len(), 2);
    assert_eq!(submission.targets[0].state, TargetState::Succeeded);
    assert!(submission.targets[0].is_success());
    assert!(submission.targets[1].is_attempted());
    submission.validate(&rules).expect("it conforms");
}

#[test]
fn a_submission_with_no_targets_is_pending() {
    let rules = rules();
    let submission = Submission::new(&rules, post(), Vec::new()).expect("a submission");
    assert_eq!(submission.status, Status::Pending);
    submission.validate(&rules).expect("it conforms");
}

#[test]
fn every_target_accepting_is_posted() {
    let rules = rules();
    let submission =
        Submission::new(&rules, post(), vec![accepted("a"), accepted("b")]).expect("a submission");
    assert_eq!(submission.status, Status::Posted);
    submission.validate(&rules).expect("it conforms");
}

#[test]
fn a_target_reports_once() {
    let rules = rules();
    let error =
        Submission::new(&rules, post(), vec![accepted("a"), refused("a")]).expect_err("a refusal");
    assert_eq!(error.code(), "duplicate_target");
    assert_eq!(
        error,
        Error::DuplicateTarget(channel("chat.example", "a")),
        "the target named is the one that reported twice"
    );
}

#[test]
fn a_target_must_be_a_subject_identifier() {
    let rules = rules();
    for bad in [
        "",
        "channel-1",
        "urn:example:chat.example:channel:",
        "urn:example:chat.example:abc",
        "urn:diverge:chat.example:channel:ops",
        "urn:example:chat.example:channel:Ops",
    ] {
        let error = Submission::new(&rules, post(), vec![TargetResult::not_attempted(bad)])
            .expect_err("a refusal");
        assert!(
            matches!(error.code(), "invalid_identifier" | "missing_field"),
            "{bad:?} gave {}",
            error.code()
        );
    }
    Submission::new(
        &rules,
        post(),
        vec![TargetResult::not_attempted(channel(
            "chat.example",
            "ops-1",
        ))],
    )
    .expect("a target that resolves");
}

#[test]
fn a_success_needs_a_receipt_and_an_instant() {
    let rules = rules();
    let result = accepted("a");
    result.validate(&rules).expect("a success with evidence");

    let mut receiptless = accepted("a");
    receiptless.receipt = None;
    assert_eq!(code(receiptless.validate(&rules)), "missing_field");
    assert_eq!(
        code(Submission::new(&rules, post(), vec![receiptless])),
        "missing_field"
    );

    let mut timeless = accepted("a");
    timeless.attempted_at = None;
    assert_eq!(code(timeless.validate(&rules)), "missing_field");

    let mut blank = accepted("a");
    blank.receipt = Some("  ".to_owned());
    assert_eq!(code(blank.validate(&rules)), "missing_field");
}

#[test]
fn a_failure_needs_an_explanation() {
    let rules = rules();
    refused("a")
        .validate(&rules)
        .expect("a failure with a reason");

    let mut unexplained = refused("a");
    unexplained.detail = None;
    assert_eq!(code(unexplained.validate(&rules)), "missing_field");

    let mut blank = refused("a");
    blank.detail = Some(" ".to_owned());
    assert_eq!(code(blank.validate(&rules)), "missing_field");

    // A failure that carries a receipt is not a failure: a receipt is what a target returns when it
    // accepts the post.
    let mut contradictory = refused("a");
    contradictory.receipt = Some("receipt-a".to_owned());
    assert_eq!(code(contradictory.validate(&rules)), "schema_violation");
}

#[test]
fn a_target_nobody_attempted_carries_no_evidence() {
    let rules = rules();
    waiting("a")
        .validate(&rules)
        .expect("a target still waiting");

    let mut with_receipt = waiting("a");
    with_receipt.receipt = Some("receipt-a".to_owned());
    assert_eq!(code(with_receipt.validate(&rules)), "schema_violation");

    let mut with_instant = waiting("a");
    with_instant.attempted_at = Some(AT.to_owned());
    assert_eq!(code(with_instant.validate(&rules)), "schema_violation");
}

#[test]
fn an_outcome_timestamp_must_be_an_instant() {
    let rules = rules();
    for bad in ["yesterday", "2026-12-26", "", "2026-12-26T10:00:00"] {
        let result = TargetResult::succeeded(channel("chat.example", "a"), "receipt-a", bad);
        assert_eq!(
            code(result.validate(&rules)),
            "invalid_timestamp",
            "{bad:?}"
        );
    }
}

// The stored status is a cache for readers; a cache that has drifted is refused, not repaired.
#[test]
fn a_status_that_disagrees_with_the_results_is_refused() {
    let rules = rules();
    let mut submission =
        Submission::new(&rules, post(), vec![accepted("a"), refused("b")]).expect("a submission");
    assert_eq!(submission.status, Status::Partial);
    for wrong in [Status::Posted, Status::Failed, Status::Pending] {
        submission.status = wrong;
        assert_eq!(
            code(submission.validate(&rules)),
            "schema_violation",
            "{wrong:?} does not describe the results"
        );
        assert_eq!(
            submission.aggregate_status(),
            Status::Partial,
            "the derived value does not move with the stored one"
        );
    }
}

#[test]
fn a_submission_round_trips_through_json() {
    let rules = rules();
    let submission = Submission::new(&rules, post(), vec![accepted("a"), waiting("b")])
        .expect("a submission")
        .submitted_at("2026-12-26T10:05:00Z");
    let encoded = serde_json::to_string(&submission).expect("it serialises");
    let decoded: Submission = serde_json::from_str(&encoded).expect("it deserialises");
    assert_eq!(decoded, submission);
    assert_eq!(decoded.post.dedupe_key(), "forum.example:abc123");
    assert_eq!(decoded.status, Status::Partial);
    assert_eq!(decoded.aggregate_status(), decoded.status);
    decoded.validate(&rules).expect("it still conforms");
}

#[test]
fn a_submission_timestamp_must_be_an_instant() {
    let rules = rules();
    let mut submission =
        Submission::new(&rules, post(), vec![accepted("a")]).expect("a submission");
    submission.submitted_at = Some("last tuesday".to_owned());
    assert_eq!(code(submission.validate(&rules)), "invalid_timestamp");
    assert_eq!(
        code(
            Submission::new(&rules, post(), vec![accepted("a")])
                .expect("a submission")
                .submitted_at("")
                .validate(&rules)
        ),
        "missing_field"
    );
}

#[test]
fn a_submission_from_another_contract_is_refused() {
    let rules = rules();
    let other = Rules::new(
        Profile::default_profile_for_estate("example").expect("an estate name"),
        Contract::new(
            "another-deployment.post/v1",
            "another-deployment.submission/v1",
            ContentAddress::new("artifact", "sha256").expect("a rule"),
        )
        .expect("a contract"),
    )
    .expect("rules");
    let mut submission =
        Submission::new(&rules, post(), vec![accepted("a")]).expect("a submission");
    assert_eq!(code(submission.validate(&other)), "schema_violation");
    submission.schema = String::new();
    assert_eq!(code(submission.validate(&rules)), "missing_field");
}

#[test]
fn a_submission_carries_the_post_it_publishes() {
    let rules = rules();
    let mut submission =
        Submission::new(&rules, post(), vec![accepted("a")]).expect("a submission");
    submission.post.body = "  ".to_owned();
    assert_eq!(
        code(submission.validate(&rules)),
        "missing_field",
        "a submission is refused when its post is not a post"
    );
}
