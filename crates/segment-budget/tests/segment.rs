//! Segment budget tests: the reference's 26, then the packet vectors.
//!
//! Every fixture is inert: payers are `diverge:participant:<name>`, story ids are `story-<n>`.

use naming_profile::{Profile, Registry};
use segment_budget::{
    ContextPacket, ErrorKind, MapStories, Policy, ReasonCode, SegmentPlan, SegmentRequest,
    StorySnapshot, StorySource, Verdict, decide, decide_mapping, request_from_json,
};
use serde_json::Value as Json;

fn registry() -> Registry {
    Profile::default_profile()
        .to_role_registry()
        .expect("the default profile renders")
}

const PAYER: &str = "diverge:participant:bob";

fn base() -> SegmentRequest {
    SegmentRequest {
        story: StorySnapshot {
            id: "story-1".to_owned(),
            subject: "Add the ward context cap to the dispatch payload".to_owned(),
            state: "Running".to_owned(),
            attempt: 1,
            branch: Some("feat/ward-cap".to_owned()),
            description: "The conductor must pass the ward's cap into the payload.".to_owned(),
            acceptance: vec![
                "the cap is passed".to_owned(),
                "an oversized packet is refused".to_owned(),
            ],
            remaining_work: vec![
                "write the payload field".to_owned(),
                "open the PR".to_owned(),
            ],
            checkpoint_sha: Some("a".repeat(40)),
        },
        plan: SegmentPlan {
            agent: PAYER.to_owned(),
            ward: "surgical".to_owned(),
            context_cap_tokens: 26_000,
            consumed_tokens: 12_000,
            elapsed_s: 300,
            requested_seconds: None,
            requester: None,
            on_behalf_of: None,
        },
    }
}

fn with(edit: impl FnOnce(&mut SegmentRequest)) -> SegmentRequest {
    let mut request = base();
    edit(&mut request);
    request
}

fn run(request: &SegmentRequest) -> segment_budget::Decision {
    decide(request, &Policy::default(), &registry()).expect("decided")
}

// --- TestAdmission ----------------------------------------------------------

#[test]
fn test_default_request_continues() {
    // ported: tests/test_segment.py::TestAdmission::test_default_request_continues
    let result = run(&base());
    assert_eq!(result.verdict, Verdict::Continue);
    assert_eq!(result.reason_code, ReasonCode::BudgetGranted);
    assert_eq!(result.budget.seconds, 1800);
}

#[test]
fn test_a_larger_request_is_an_extension_granted_before_dispatch() {
    // ported: TestAdmission::test_a_larger_request_is_an_extension_granted_before_dispatch
    let result = run(&with(|r| r.plan.requested_seconds = Some(2400)));
    assert_eq!(result.verdict, Verdict::Extend);
    assert_eq!(result.budget.seconds, 2400);
}

#[test]
fn test_the_budget_never_exceeds_the_policy_ceiling() {
    // ported: TestAdmission::test_the_budget_never_exceeds_the_policy_ceiling
    let result = run(&with(|r| r.plan.requested_seconds = Some(99_999)));
    assert_eq!(result.budget.seconds, 3600);
}

#[test]
fn test_remaining_elapsed_time_splits_instead_of_dying_on_the_clock() {
    // ported: TestAdmission::test_remaining_elapsed_time_splits_instead_of_dying_on_the_clock
    let result = run(&with(|r| r.plan.elapsed_s = 1500));
    assert_eq!(result.verdict, Verdict::Split);
    assert_eq!(result.reason_code, ReasonCode::CheckpointRequired);
    assert_eq!(result.resume_from, Some("a".repeat(40)));
}

#[test]
fn test_split_happens_below_the_wall_clock_not_at_it() {
    // ported: TestAdmission::test_split_happens_below_the_wall_clock_not_at_it
    assert_eq!(
        run(&with(|r| r.plan.elapsed_s = 1441)).verdict,
        Verdict::Split
    );
    assert_eq!(
        run(&with(|r| r.plan.elapsed_s = 1439)).verdict,
        Verdict::Continue
    );
}

// --- TestCloses -------------------------------------------------------------

#[test]
fn test_spent_attempts_close_with_a_reason() {
    // ported: TestCloses::test_spent_attempts_close_with_a_reason
    let result = run(&with(|r| r.story.attempt = 4));
    assert_eq!(result.verdict, Verdict::Close);
    assert_eq!(result.reason_code, ReasonCode::AttemptsExhausted);
}

#[test]
fn test_a_packet_over_the_ward_cap_is_refused_not_truncated() {
    // ported: TestCloses::test_a_packet_over_the_ward_cap_is_refused_not_truncated
    let result = run(&with(|r| r.plan.context_cap_tokens = 60));
    assert_eq!(result.verdict, Verdict::Close);
    assert_eq!(result.reason_code, ReasonCode::CapExceeded);
    assert_eq!(result.budget, segment_budget::Budget::NONE);
    assert!(result.context.tokens_est > 60);
}

#[test]
fn test_nothing_remaining_is_not_a_segment() {
    // ported: TestCloses::test_nothing_remaining_is_not_a_segment
    let result = run(&with(|r| r.story.remaining_work.clear()));
    assert_eq!(result.verdict, Verdict::Close);
    assert_eq!(result.reason_code, ReasonCode::NothingRemaining);
}

#[test]
fn test_close_prefers_the_cap_check_over_granting_budget() {
    // ported: TestCloses::test_close_prefers_the_cap_check_over_granting_budget
    let result = run(&with(|r| {
        r.plan.context_cap_tokens = 10;
        r.plan.requested_seconds = Some(3000);
    }));
    assert_eq!(result.verdict, Verdict::Close);
}

// --- TestAttribution --------------------------------------------------------

#[test]
fn test_a_segment_without_a_payer_is_refused() {
    // ported: TestAttribution::test_a_segment_without_a_payer_is_refused
    let error = decide(
        &with(|r| r.plan.agent = "bob".to_owned()),
        &Policy::default(),
        &registry(),
    )
    .expect_err("an unattributed segment must not decide");
    assert_eq!(error.kind(), ErrorKind::Unattributed);
    assert!(error.message().contains("attributed payer"), "{error}");
}

#[test]
fn test_a_chat_user_is_not_a_payer() {
    // ported: TestAttribution::test_a_matrix_user_is_not_a_payer
    let error = decide(
        &with(|r| r.plan.agent = "@bob:chat.example".to_owned()),
        &Policy::default(),
        &registry(),
    )
    .expect_err("a chat handle is not a payer");
    assert_eq!(error.kind(), ErrorKind::Unattributed);
}

#[test]
fn test_the_cost_row_names_the_payer_and_the_requester() {
    // ported: TestAttribution::test_the_cost_row_names_the_payer_and_the_requester
    let result = run(&with(|r| {
        r.plan.requester = Some("diverge:participant:gustave".to_owned());
        r.plan.on_behalf_of = Some("chat:12345".to_owned());
    }));
    assert_eq!(result.cost.payer, PAYER);
    assert_eq!(
        result.cost.requester.as_deref(),
        Some("diverge:participant:gustave")
    );
    assert_eq!(result.cost.on_behalf_of.as_deref(), Some("chat:12345"));
}

#[test]
fn test_cost_is_unpriced_while_no_contract_exists_and_says_why() {
    // ported: TestAttribution::test_cost_is_unpriced_while_no_contract_exists_and_says_why
    // Deviation: the reference's reason names one tracker's doctype; this one names the fact.
    let cost = run(&base()).cost;
    assert!(!cost.priced);
    assert_eq!(cost.estimate, None);
    assert!(cost.reason.contains("pricing contract"), "{}", cost.reason);
}

// --- TestPacket -------------------------------------------------------------

#[test]
fn test_the_packet_is_story_shaped_not_repository_shaped() {
    // ported: TestPacket::test_the_packet_is_story_shaped_not_repository_shaped
    let decision = run(&base());
    let rendered: Json =
        serde_json::from_str(&decision.to_json_string().expect("renders")).expect("valid JSON");
    let packet = &rendered["context"]["packet"];
    assert_eq!(packet["story"]["id"], "story-1");
    assert_eq!(packet["acceptance"][0], "the cap is passed");
    assert_eq!(packet["checkpoint"]["sha"], "a".repeat(40));
    assert!(packet["files"].is_null());
    assert!(packet["repo"].is_null());
}

#[test]
fn test_the_digest_is_stable_and_excludes_itself() {
    // ported: TestPacket::test_the_digest_is_stable_and_excludes_itself
    let first = run(&base()).context.digest;
    let second = run(&base()).context.digest;
    assert_eq!(first, second);
    assert!(first.starts_with("sha256:"));
    assert_eq!(first.len(), "sha256:".len() + 64);
}

#[test]
fn test_the_digest_changes_when_the_work_changes() {
    // ported: TestPacket::test_the_digest_changes_when_the_work_changes
    assert_ne!(
        run(&base()).context.digest,
        run(&with(
            |r| r.story.remaining_work = vec!["something else".to_owned()]
        ))
        .context
        .digest
    );
}

#[test]
fn test_the_estimate_reports_its_method() {
    // ported: TestPacket::test_the_estimate_reports_its_method
    let context = run(&base()).context;
    assert_eq!(context.tokens_method, "chars/4 x1.10");
    assert!(context.tokens_est > 0 && context.tokens_est < context.cap);
}

#[test]
fn test_the_token_budget_stays_inside_the_cap() {
    // ported: TestPacket::test_the_token_budget_stays_inside_the_cap
    let result = run(&base());
    assert!(result.budget.tokens <= 26_000 - result.context.tokens_est);
}

// --- TestContractShape ------------------------------------------------------

#[test]
fn test_unknown_fields_are_refused_rather_than_ignored() {
    // ported: TestContractShape::test_unknown_fields_are_refused_rather_than_ignored
    let payload = serde_json::json!({
        "story_id": "story-1", "agent": PAYER, "ward": "w",
        "context_cap_tokens": 100, "budget": 9
    });
    let error = decide_mapping(&payload, &Policy::default(), &registry())
        .expect_err("an unknown field must not be ignored");
    assert!(error.message().contains("unknown segment field"), "{error}");
}

#[test]
fn test_mapping_round_trip_matches_the_struct_path() {
    // ported: TestContractShape::test_mapping_round_trip_matches_the_dataclass_path
    let payload = serde_json::json!({
        "story_id": "story-1", "agent": PAYER, "ward": "surgical",
        "context_cap_tokens": 26000, "remaining_work": ["one"]
    });
    let mapped = decide_mapping(&payload, &Policy::default(), &registry()).expect("decides");
    let direct = decide(
        &request_from_json(&payload).expect("parses"),
        &Policy::default(),
        &registry(),
    )
    .expect("decides");
    assert_eq!(mapped.verdict, direct.verdict);
    assert_eq!(mapped.context.digest, direct.context.digest);
}

// --- TestCli, as the API seam ----------------------------------------------

#[test]
fn test_decide_prints_the_contract_json() {
    // ported: TestCli::test_decide_prints_the_contract_json — no binary in a library crate, so the
    // assertion is the seam's own: a payload in, contract JSON out, verdict readable.
    let payload = serde_json::json!({
        "story_id": "story-1", "agent": PAYER, "ward": "surgical",
        "context_cap_tokens": 26000, "remaining_work": ["one"]
    });
    let decision = decide_mapping(&payload, &Policy::default(), &registry()).expect("decides");
    let rendered = decision.to_json_string().expect("renders");
    let parsed: Json = serde_json::from_str(&rendered).expect("valid JSON");
    assert_eq!(parsed["verdict"], "continue");
    assert_eq!(parsed["context"]["packet"]["story"]["id"], "story-1");
}

#[test]
fn test_unattributed_agent_is_a_clean_error_not_a_traceback() {
    // ported: TestCli::test_unattributed_agent_is_a_clean_error_not_a_traceback
    let payload = serde_json::json!({
        "story_id": "story-1", "agent": "bob", "ward": "w",
        "context_cap_tokens": 100, "remaining_work": ["x"]
    });
    let error = decide_mapping(&payload, &Policy::default(), &registry())
        .expect_err("an unattributed agent must be refused");
    assert!(error.message().contains("attributed payer"), "{error}");
}

// --- TestRunnable -----------------------------------------------------------

#[test]
fn test_a_merged_story_gets_no_budget() {
    // ported: TestRunnable::test_a_merged_story_gets_no_budget
    let result = run(&with(|r| r.story.state = "Merged".to_owned()));
    assert_eq!(result.verdict, Verdict::Close);
    assert_eq!(result.reason_code, ReasonCode::StoryNotRunnable);
    assert!(result.reason.contains("Merged"), "{}", result.reason);
}

#[test]
fn test_a_story_in_review_is_a_handoff_not_a_segment() {
    // ported: TestRunnable::test_a_story_in_review_is_a_handoff_not_a_segment
    assert_eq!(
        run(&with(|r| r.story.state = "Review".to_owned())).reason_code,
        ReasonCode::StoryNotRunnable
    );
}

#[test]
fn test_runnable_states_are_not_closed() {
    // ported: TestRunnable::test_runnable_states_are_not_closed — the reference's parametrize, as a
    // loop. Case is ignored, which the reference does not do.
    for state in ["Proposed", "Ready", "Assigned", "Running", "running"] {
        let verdict = run(&with(|r| r.story.state = state.to_owned())).verdict;
        assert!(
            matches!(
                verdict,
                Verdict::Continue | Verdict::Extend | Verdict::Split
            ),
            "{state} was closed"
        );
    }
}

#[test]
fn test_the_state_check_comes_before_a_cap_refusal() {
    // ported: TestRunnable::test_the_state_check_comes_before_a_cap_refusal
    let result = run(&with(|r| {
        r.story.state = "done".to_owned();
        r.plan.context_cap_tokens = 10;
    }));
    assert_eq!(result.reason_code, ReasonCode::StoryNotRunnable);
}

// --- the story source seam --------------------------------------------------

#[test]
fn a_request_can_be_built_from_a_story_source() {
    let mut stories = MapStories::new();
    stories.insert(base().story);
    let plan = SegmentPlan {
        agent: PAYER.to_owned(),
        ward: "surgical".to_owned(),
        context_cap_tokens: 26_000,
        ..SegmentPlan::default()
    };
    let request =
        SegmentRequest::from_source(&stories, "story-1", plan).expect("the source has the story");
    assert_eq!(
        decide(&request, &Policy::default(), &registry())
            .expect("decides")
            .verdict,
        Verdict::Continue
    );

    let missing = SegmentRequest::from_source(&stories, "story-404", SegmentPlan::default())
        .expect_err("an unknown story must not be invented");
    assert_eq!(missing.kind(), ErrorKind::Source);
}

#[test]
fn the_source_trait_is_the_only_place_a_story_comes_from() {
    struct Refuses;
    impl StorySource for Refuses {
        fn snapshot(&self, story_id: &str) -> Result<StorySnapshot, segment_budget::Error> {
            Err(segment_budget::Error::new(
                ErrorKind::Source,
                format!("no story '{story_id}' here"),
            ))
        }
    }
    let error = SegmentRequest::from_source(&Refuses, "story-1", SegmentPlan::default())
        .expect_err("a refusing source is an error, not a default story");
    assert_eq!(error.kind(), ErrorKind::Source);
}

// --- golden vectors ---------------------------------------------------------

const REQUESTS: &str = include_str!("vectors/requests.json");
const PACKETS: &str = include_str!("vectors/packets.json");

#[test]
fn packet_digests_and_estimates_match_the_reference() {
    // The vectors were produced by scripts/ref-segment.py, which carries the reference's packet
    // builder and token estimate unchanged. A port that agrees only with itself proves nothing.
    let packets: Vec<Json> = serde_json::from_str(PACKETS).expect("vectors parse");
    assert_eq!(packets.len(), 3, "one vector per fixture request");
    for vector in &packets {
        let payload = vector["story_id"].as_str().expect("story id");
        let request = request_for(payload);
        let packet = ContextPacket::build(&request);
        assert_eq!(
            packet.digest().expect("digest"),
            vector["digest"].as_str().expect("digest"),
            "{payload}: digest"
        );
        let body = packet.body_text().expect("body");
        assert_eq!(
            body,
            vector["body"].as_str().expect("body"),
            "{payload}: body text"
        );
        assert_eq!(
            body.chars().count(),
            vector["body_chars"].as_u64().expect("chars") as usize,
            "{payload}: character count"
        );
        let estimate = segment_budget::estimate_tokens(&body);
        assert_eq!(
            estimate.tokens,
            vector["tokens"].as_u64().expect("tokens"),
            "{payload}: tokens"
        );
    }
}

#[test]
fn the_digest_is_the_canonical_digest_of_the_packet() {
    // The packet digest must be canonical-json's answer, not a second serialiser that happens to
    // agree today. Strip the digest, canonicalise, and compare.
    for vector in serde_json::from_str::<Vec<Json>>(PACKETS).expect("vectors parse") {
        let digest = vector["digest"].as_str().expect("digest");
        let mut body = vector["packet"].clone();
        let map = body.as_object_mut().expect("packet is an object");
        assert!(
            map.remove("digest").is_some(),
            "the packet carries its digest"
        );
        let parsed = canonical_json::from_json(&serde_json::to_string(&body).expect("renders"))
            .expect("the packet is a canonical document");
        let expected = canonical_json::canonical_sha256(&parsed).expect("digests");
        assert_eq!(
            digest,
            format!("sha256:{expected}"),
            "{}: the digest is not canonical-json's",
            vector["story_id"]
        );
    }
}

#[test]
fn the_request_fixtures_parse_through_the_contract() {
    let requests: Vec<Json> = serde_json::from_str(REQUESTS).expect("fixtures parse");
    for payload in &requests {
        let request = request_from_json(payload).expect("the contract accepts the fixture");
        assert!(!request.story.id.is_empty());
        decide(&request, &Policy::default(), &registry())
            .unwrap_or_else(|e| panic!("{:?}: {e}", request.story.id));
    }
}

/// The fixture request, parsed through the contract so the vector and the crate agree on the input.
fn request_for(story_id: &str) -> SegmentRequest {
    let requests: Vec<Json> = serde_json::from_str(REQUESTS).expect("fixtures parse");
    let payload = requests
        .iter()
        .find(|payload| payload["story_id"] == story_id)
        .unwrap_or_else(|| panic!("no fixture for {story_id}"));
    request_from_json(payload).expect("the contract accepts the fixture")
}
