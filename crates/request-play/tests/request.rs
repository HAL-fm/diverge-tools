//! Requests: bounded by construction, judged from an instant the caller supplies.

use request_play::{
    Answer, AnswerRequirement, AnswerShape, Bid, Direction, Evidence, Instant, MissingField,
    Refusal, Request, RequestDraft, RequestError, Role, RoleId, ScoringRule,
};

/// The instant every request in these tests is built at.
const BUILT_AT: Instant = Instant::from_secs(1_000);

/// The expiry every request in these tests declares: sixty seconds after `BUILT_AT`.
const EXPIRY: Instant = Instant::from_secs(1_060);

/// An identifier in the default namespace, for tests only.
fn id(role_name: &str, local: &str) -> RoleId {
    let role = Role::in_default_namespace(role_name).expect("test role is a segment");
    RoleId::new(role, local).expect("test local name is a segment")
}

/// A digest-shaped string, distinct for each `seed`.
fn digest(seed: u8) -> String {
    format!("{seed:02x}").repeat(32)
}

/// A citation about `local`, at a digest that depends on `seed`.
fn citation(local: &str, seed: u8) -> Evidence {
    Evidence::new(id("evidence", local), digest(seed))
}

/// A scoring rule admitting 0.0 through 10.0, where a higher score wins.
fn rule() -> ScoringRule {
    ScoringRule::new(0.0, 10.0, Direction::Higher).expect("test rule is bounded")
}

/// A complete, bounded draft.
fn draft() -> RequestDraft {
    RequestDraft::new()
        .with_id(id("request", "r-1"))
        .with_requester(id("participant", "asker"))
        .with_respondent(id("participant", "answerer"))
        .with_body("should the change proceed")
        .with_answer(AnswerRequirement::verdict(1, true).expect("test requirement pins a byte"))
        .with_expiry(EXPIRY)
        .with_scoring(rule())
        .with_evidence(vec![citation("e-1", 1)])
}

/// The refusal code of a failed build.
fn build_code(draft: RequestDraft) -> &'static str {
    match Request::build(draft, BUILT_AT) {
        Ok(_) => "built",
        Err(error) => error.code(),
    }
}

/// The refusal code of a failed judgement.
fn refusal_code(outcome: Result<impl std::fmt::Debug, Refusal>) -> &'static str {
    match outcome {
        Ok(_) => "accepted",
        Err(refusal) => refusal.code(),
    }
}

#[test]
fn a_complete_draft_builds_a_bounded_request() {
    let request = Request::build(draft(), BUILT_AT).expect("the draft declares every part");
    assert_eq!(request.id().text(), "diverge:request:r-1");
    assert_eq!(request.requester().text(), "diverge:participant:asker");
    assert_eq!(request.respondent().text(), "diverge:participant:answerer");
    assert_eq!(request.body(), "should the change proceed");
    assert_eq!(request.expiry(), EXPIRY);
    assert_eq!(request.scoring(), rule());
    assert_eq!(request.evidence().len(), 1);
    assert_eq!(request.answer_requirement().shape(), AnswerShape::Verdict);
}

#[test]
fn a_draft_without_an_expiry_is_unbounded_and_refused() {
    let incomplete = RequestDraft::new()
        .with_id(id("request", "r-1"))
        .with_requester(id("participant", "asker"))
        .with_respondent(id("participant", "answerer"))
        .with_body("should the change proceed")
        .with_answer(AnswerRequirement::verdict(1, true).expect("test requirement"))
        .with_scoring(rule())
        .with_evidence(vec![citation("e-1", 1)]);
    match Request::build(incomplete, BUILT_AT) {
        Err(error) => {
            assert_eq!(error.code(), "missing_expiry");
            assert_eq!(error, RequestError::Missing(MissingField::Expiry));
        }
        Ok(_) => panic!("a draft without an expiry was built"),
    }
    assert!(Request::build(draft(), BUILT_AT).is_ok());
}

#[test]
fn a_draft_without_an_answer_requirement_is_refused() {
    let draft = RequestDraft::new()
        .with_id(id("request", "r-1"))
        .with_requester(id("participant", "asker"))
        .with_respondent(id("participant", "answerer"))
        .with_body("should the change proceed")
        .with_expiry(EXPIRY)
        .with_scoring(rule())
        .with_evidence(vec![citation("e-1", 1)]);
    assert_eq!(build_code(draft), "missing_answer_requirement");
}

#[test]
fn a_draft_without_a_scoring_rule_is_refused() {
    let draft = RequestDraft::new()
        .with_id(id("request", "r-1"))
        .with_requester(id("participant", "asker"))
        .with_respondent(id("participant", "answerer"))
        .with_body("should the change proceed")
        .with_answer(AnswerRequirement::verdict(1, true).expect("test requirement"))
        .with_expiry(EXPIRY)
        .with_evidence(vec![citation("e-1", 1)]);
    assert_eq!(build_code(draft), "missing_scoring_rule");
}

#[test]
fn a_draft_without_evidence_is_refused() {
    assert_eq!(
        build_code(draft().with_evidence(Vec::new())),
        "missing_evidence"
    );
}

#[test]
fn a_draft_without_an_identifier_is_refused() {
    let draft = RequestDraft::new()
        .with_requester(id("participant", "asker"))
        .with_respondent(id("participant", "answerer"))
        .with_body("should the change proceed")
        .with_answer(AnswerRequirement::verdict(1, true).expect("test requirement"))
        .with_expiry(EXPIRY)
        .with_scoring(rule())
        .with_evidence(vec![citation("e-1", 1)]);
    assert_eq!(build_code(draft), "missing_identifier");
}

#[test]
fn a_draft_without_a_respondent_is_refused() {
    let draft = RequestDraft::new()
        .with_id(id("request", "r-1"))
        .with_requester(id("participant", "asker"))
        .with_body("should the change proceed")
        .with_answer(AnswerRequirement::verdict(1, true).expect("test requirement"))
        .with_expiry(EXPIRY)
        .with_scoring(rule())
        .with_evidence(vec![citation("e-1", 1)]);
    assert_eq!(build_code(draft), "missing_respondent");
}

#[test]
fn an_expiry_before_the_construction_instant_is_refused() {
    let early = RequestDraft::new()
        .with_id(id("request", "r-1"))
        .with_requester(id("participant", "asker"))
        .with_respondent(id("participant", "answerer"))
        .with_body("should the change proceed")
        .with_answer(AnswerRequirement::verdict(1, true).expect("test requirement"))
        .with_expiry(BUILT_AT.plus_secs(-1))
        .with_scoring(rule())
        .with_evidence(vec![citation("e-1", 1)]);
    match Request::build(early, BUILT_AT) {
        Err(error) => {
            assert_eq!(error.code(), "expiry_not_after");
            assert_eq!(
                error,
                RequestError::ExpiryNotAfter {
                    expiry: BUILT_AT.plus_secs(-1),
                    at: BUILT_AT,
                }
            );
        }
        Ok(_) => panic!("a request that was already spent was built"),
    }
}

#[test]
fn an_expiry_equal_to_the_construction_instant_is_refused() {
    let draft = RequestDraft::new()
        .with_id(id("request", "r-1"))
        .with_requester(id("participant", "asker"))
        .with_respondent(id("participant", "answerer"))
        .with_body("should the change proceed")
        .with_answer(AnswerRequirement::verdict(1, true).expect("test requirement"))
        .with_expiry(BUILT_AT)
        .with_scoring(rule())
        .with_evidence(vec![citation("e-1", 1)]);
    assert_eq!(build_code(draft), "expiry_not_after");
}

#[test]
fn a_requester_may_not_address_itself() {
    let draft = draft().with_respondent(id("participant", "asker"));
    assert_eq!(build_code(draft), "requester_is_respondent");
}

#[test]
fn a_blank_body_is_refused() {
    assert_eq!(build_code(draft().with_body("   \n\t ")), "empty_body");
}

#[test]
fn the_same_content_cited_twice_is_refused() {
    let draft = draft().with_evidence(vec![citation("e-1", 1), citation("e-2", 1)]);
    match Request::build(draft, BUILT_AT) {
        Err(error) => {
            assert_eq!(error.code(), "duplicate_evidence");
            assert_eq!(
                error,
                RequestError::DuplicateEvidence {
                    index: 1,
                    digest: digest(1),
                }
            );
        }
        Ok(_) => panic!("a request citing one digest twice was built"),
    }
}

#[test]
fn evidence_that_is_a_claim_rather_than_a_citation_is_refused() {
    let short = draft().with_evidence(vec![Evidence::new(id("evidence", "e-1"), "abc")]);
    assert_eq!(build_code(short), "malformed_evidence");
    let upper = draft().with_evidence(vec![Evidence::new(
        id("evidence", "e-1"),
        digest(0xab).to_uppercase(),
    )]);
    assert_eq!(build_code(upper), "malformed_evidence");
    let not_hex = draft().with_evidence(vec![Evidence::new(id("evidence", "e-1"), "z".repeat(64))]);
    assert_eq!(build_code(not_hex), "malformed_evidence");
}

#[test]
fn an_expired_request_is_refused_when_it_is_judged() {
    let request = Request::build(draft(), BUILT_AT).expect("the draft is bounded");
    let answer = Answer::verdict(&request, "yes").citing(vec![citation("e-2", 2)]);
    assert!(request.admits(EXPIRY.plus_secs(-1)).is_ok());
    assert_eq!(refusal_code(request.admits(EXPIRY)), "expired");
    assert_eq!(
        refusal_code(request.judge_answer(&answer, EXPIRY.plus_secs(1))),
        "expired"
    );
    assert!(!request.is_spent_at(EXPIRY.plus_secs(-1)));
    assert!(request.is_spent_at(EXPIRY));
}

#[test]
fn expiry_is_decided_by_the_instant_supplied_not_by_a_clock() {
    // One request, judged at three instants: nothing else changes, so the answer is a function of the
    // instant the caller passes and never of the time the test happened to run.
    let request = Request::build(draft(), BUILT_AT).expect("the draft is bounded");
    let answer = Answer::verdict(&request, "yes").citing(vec![citation("e-2", 2)]);
    assert!(request.judge_answer(&answer, BUILT_AT).is_ok());
    assert!(request.judge_answer(&answer, EXPIRY.plus_secs(-1)).is_ok());
    assert_eq!(
        refusal_code(request.judge_answer(&answer, EXPIRY)),
        "expired"
    );
}

#[test]
fn an_answer_of_the_wrong_shape_is_refused() {
    let request = Request::build(draft(), BUILT_AT).expect("the draft is bounded");
    let prose = Answer::prose(&request, "yes, but").citing(vec![citation("e-2", 2)]);
    match request.judge_answer(&prose, BUILT_AT) {
        Err(refusal) => {
            assert_eq!(refusal.code(), "answer_shape_mismatch");
            assert_eq!(
                refusal,
                Refusal::AnswerShapeMismatch {
                    declared: "text",
                    required: "verdict",
                }
            );
        }
        Ok(_) => panic!("a text answer satisfied a verdict requirement"),
    }
}

#[test]
fn an_answer_shorter_than_the_requirement_is_refused() {
    let draft = draft().with_answer(
        AnswerRequirement::new(AnswerShape::Verdict, 4, false).expect("test requirement"),
    );
    let request = Request::build(draft, BUILT_AT).expect("the draft is bounded");
    let terse = Answer::verdict(&request, "ok");
    match request.judge_answer(&terse, BUILT_AT) {
        Err(refusal) => {
            assert_eq!(refusal.code(), "answer_too_short");
            assert_eq!(
                refusal,
                Refusal::AnswerTooShort {
                    required_bytes: 4,
                    got_bytes: 2,
                }
            );
        }
        Ok(_) => panic!("a two-byte answer satisfied a four-byte requirement"),
    }
}

#[test]
fn an_answer_that_cites_nothing_is_refused_when_the_request_demands_evidence() {
    let request = Request::build(draft(), BUILT_AT).expect("the draft is bounded");
    assert_eq!(
        refusal_code(request.judge_answer(&Answer::verdict(&request, "yes"), BUILT_AT)),
        "evidence_required"
    );
}

#[test]
fn an_accepted_answer_carries_the_verdict_and_the_instant() {
    let request = Request::build(draft(), BUILT_AT).expect("the draft is bounded");
    let answer = Answer::verdict(&request, "yes").citing(vec![citation("e-2", 2)]);
    let accepted = request
        .judge_answer(&answer, BUILT_AT.plus_secs(30))
        .expect("the answer is in time, the right shape, and cites evidence");
    assert_eq!(accepted.request(), request.id());
    assert_eq!(accepted.part().name(), "answer");
    assert_eq!(accepted.at(), BUILT_AT.plus_secs(30));
    assert_eq!(accepted.score(), None);
}

#[test]
fn a_score_answer_carries_its_score_through_to_the_acceptance() {
    let draft = draft().with_answer(AnswerRequirement::score(true).expect("test requirement"));
    let request = Request::build(draft, BUILT_AT).expect("the draft is bounded");
    let answer = Answer::scored(&request, 7.5, "seven and a half").citing(vec![citation("e-2", 2)]);
    let accepted = request
        .judge_answer(&answer, BUILT_AT)
        .expect("7.5 is inside 0..=10");
    assert_eq!(accepted.score(), Some(7.5));
    assert_eq!(accepted.part().name(), "answer");
}

#[test]
fn a_score_below_the_declared_range_is_refused_rather_than_clamped() {
    let draft = draft().with_answer(AnswerRequirement::score(true).expect("test requirement"));
    let request = Request::build(draft, BUILT_AT).expect("the draft is bounded");
    let answer = Answer::scored(&request, -0.5, "below").citing(vec![citation("e-2", 2)]);
    match request.judge_answer(&answer, BUILT_AT) {
        Err(refusal) => {
            assert_eq!(refusal.code(), "score_out_of_range");
            assert_eq!(
                refusal,
                Refusal::ScoreOutOfRange {
                    part: "answer",
                    score: -0.5,
                    floor: 0.0,
                    ceiling: 10.0,
                }
            );
        }
        Ok(_) => panic!("a score below the floor was accepted"),
    }
}

#[test]
fn a_score_above_the_declared_range_is_refused_rather_than_clamped() {
    let draft = draft().with_answer(AnswerRequirement::score(true).expect("test requirement"));
    let request = Request::build(draft, BUILT_AT).expect("the draft is bounded");
    let answer = Answer::scored(&request, 10.25, "above").citing(vec![citation("e-2", 2)]);
    assert_eq!(
        refusal_code(request.judge_answer(&answer, BUILT_AT)),
        "score_out_of_range"
    );
}

#[test]
fn a_score_that_is_not_a_finite_number_is_refused() {
    let draft = draft().with_answer(AnswerRequirement::score(true).expect("test requirement"));
    let request = Request::build(draft, BUILT_AT).expect("the draft is bounded");
    for score in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let answer = Answer::scored(&request, score, "x").citing(vec![citation("e-2", 2)]);
        assert_eq!(
            refusal_code(request.judge_answer(&answer, BUILT_AT)),
            "score_not_finite"
        );
    }
}

#[test]
fn a_score_answer_without_a_score_is_refused() {
    let draft = draft().with_answer(AnswerRequirement::score(true).expect("test requirement"));
    let request = Request::build(draft, BUILT_AT).expect("the draft is bounded");
    let answer = Answer::new(&request, AnswerShape::Score, "ten").citing(vec![citation("e-2", 2)]);
    assert_eq!(
        refusal_code(request.judge_answer(&answer, BUILT_AT)),
        "missing_score"
    );
}

#[test]
fn a_verdict_carrying_a_score_is_refused() {
    let request = Request::build(draft(), BUILT_AT).expect("the draft is bounded");
    let answer = Answer::verdict(&request, "yes")
        .with_score(9.0)
        .citing(vec![citation("e-2", 2)]);
    assert_eq!(
        refusal_code(request.judge_answer(&answer, BUILT_AT)),
        "unexpected_score"
    );
}

#[test]
fn a_bid_from_the_respondent_inside_the_range_is_accepted() {
    let request = Request::build(draft(), BUILT_AT).expect("the draft is bounded");
    let bid = Bid::new(id("participant", "answerer"), 4.0).citing(vec![citation("e-3", 3)]);
    let accepted = request
        .judge_bid(&bid, BUILT_AT)
        .expect("the bid is admissible");
    assert_eq!(accepted.part().name(), "bid");
    assert_eq!(accepted.score(), Some(4.0));
    assert_eq!(accepted.request(), request.id());
}

#[test]
fn a_bid_from_a_party_the_request_did_not_address_is_refused() {
    let request = Request::build(draft(), BUILT_AT).expect("the draft is bounded");
    let bid = Bid::new(id("participant", "stranger"), 4.0).citing(vec![citation("e-3", 3)]);
    match request.judge_bid(&bid, BUILT_AT) {
        Err(refusal) => {
            assert_eq!(refusal.code(), "bid_not_from_respondent");
            assert_eq!(
                refusal,
                Refusal::BidNotFromRespondent {
                    expected: "diverge:participant:answerer".to_owned(),
                    found: "diverge:participant:stranger".to_owned(),
                }
            );
        }
        Ok(_) => panic!("a bid from an unaddressed party was accepted"),
    }
}

#[test]
fn a_bid_that_violates_the_rule_is_refused_rather_than_clamped() {
    let request = Request::build(draft(), BUILT_AT).expect("the draft is bounded");
    let out_of_range =
        Bid::new(id("participant", "answerer"), 11.0).citing(vec![citation("e-3", 3)]);
    assert_eq!(
        refusal_code(request.judge_bid(&out_of_range, BUILT_AT)),
        "score_out_of_range"
    );
    let nan = Bid::new(id("participant", "answerer"), f64::NAN).citing(vec![citation("e-3", 3)]);
    assert_eq!(
        refusal_code(request.judge_bid(&nan, BUILT_AT)),
        "score_not_finite"
    );
    let uncited = Bid::new(id("participant", "answerer"), 4.0);
    assert_eq!(
        refusal_code(request.judge_bid(&uncited, BUILT_AT)),
        "evidence_required"
    );
}

#[test]
fn an_expired_request_refuses_a_bid_too() {
    let request = Request::build(draft(), BUILT_AT).expect("the draft is bounded");
    let bid = Bid::new(id("participant", "answerer"), 4.0).citing(vec![citation("e-3", 3)]);
    assert_eq!(refusal_code(request.judge_bid(&bid, EXPIRY)), "expired");
}

#[test]
fn a_scoring_rule_must_be_bounded_and_non_empty() {
    assert_eq!(
        ScoringRule::new(10.0, 0.0, Direction::Higher)
            .expect_err("an inverted range is refused")
            .code(),
        "invalid_scoring_rule"
    );
    assert_eq!(
        ScoringRule::new(5.0, 5.0, Direction::Higher)
            .expect_err("an empty range is refused")
            .code(),
        "invalid_scoring_rule"
    );
    assert_eq!(
        ScoringRule::new(f64::NEG_INFINITY, 10.0, Direction::Higher)
            .expect_err("an unbounded floor is refused")
            .code(),
        "invalid_scoring_rule"
    );
    assert_eq!(
        ScoringRule::new(0.0, f64::NAN, Direction::Lower)
            .expect_err("a NaN ceiling is refused")
            .code(),
        "invalid_scoring_rule"
    );
}

#[test]
fn the_declared_direction_decides_which_bid_wins() {
    let higher = ScoringRule::new(0.0, 10.0, Direction::Higher).expect("test rule");
    let lower = ScoringRule::new(0.0, 10.0, Direction::Lower).expect("test rule");
    assert!(higher.beats(9.0, 4.0));
    assert!(!higher.beats(4.0, 9.0));
    assert!(lower.beats(4.0, 9.0));
    assert!(!lower.beats(4.0, 4.0));
    assert!(higher.admits(0.0) && higher.admits(10.0));
    assert!(!higher.admits(10.000_1));
    assert!(!higher.admits(f64::NAN));
}

#[test]
fn an_answer_requirement_that_pins_nothing_is_refused() {
    assert_eq!(
        AnswerRequirement::new(AnswerShape::Text, 0, false)
            .expect_err("a requirement of nothing pins nothing")
            .code(),
        "invalid_answer_requirement"
    );
}

#[test]
fn declared_shapes_and_directions_are_read_or_refused() {
    assert_eq!(
        AnswerShape::parse("score")
            .expect("a declared shape")
            .name(),
        "score"
    );
    assert_eq!(
        AnswerShape::parse("prose")
            .expect_err("prose is not one of the shapes")
            .code(),
        "invalid_answer_shape"
    );
    assert_eq!(
        Direction::parse("lower")
            .expect("a declared direction")
            .name(),
        "lower"
    );
    assert_eq!(
        Direction::parse("up")
            .expect_err("up is not a direction")
            .code(),
        "invalid_direction"
    );
}

#[test]
fn identifiers_are_one_lowercase_segment_per_part() {
    let role = Role::in_default_namespace("participant").expect("a generic role");
    assert_eq!(role.to_string(), "diverge:participant");
    let named = RoleId::new(role, "p-1").expect("a local name");
    assert_eq!(named.text(), "diverge:participant:p-1");
    assert_eq!(named.role().namespace(), "diverge");
    assert_eq!(named.role().name(), "participant");
    assert_eq!(named.local(), "p-1");

    let upper = Role::new("Diverge", "participant").expect_err("an uppercase namespace is refused");
    assert_eq!(upper.code(), "identifier_segment_byte");
    assert_eq!(upper.part(), "namespace");
    assert_eq!(upper.value(), "Diverge");
    assert_eq!(
        Role::in_default_namespace(" participant")
            .expect_err("a padded name is refused")
            .code(),
        "identifier_segment_padded"
    );
    assert_eq!(
        Role::in_default_namespace("two words")
            .expect_err("a name carrying a space is refused")
            .code(),
        "identifier_segment_byte"
    );
    assert_eq!(
        Role::in_default_namespace("a:b")
            .expect_err("a name carrying the separator is refused")
            .code(),
        "identifier_segment_byte"
    );
    assert_eq!(
        Role::in_default_namespace("")
            .expect_err("an empty name is refused")
            .code(),
        "identifier_segment_empty"
    );
    assert_eq!(
        Role::in_default_namespace(".hidden")
            .expect_err("a leading separator is refused")
            .code(),
        "identifier_segment_edge"
    );
    assert_eq!(
        Role::in_default_namespace("x".repeat(129))
            .expect_err("an overlong name is refused")
            .code(),
        "identifier_segment_overlong"
    );
}

#[test]
fn an_instant_keeps_its_sub_second_part_normalised() {
    let carried = Instant::from_parts(10, 2_500_000_000);
    assert_eq!(carried.secs(), 12);
    assert_eq!(carried.nanos(), 500_000_000);
    assert!(Instant::from_secs(1).is_before(Instant::from_secs(2)));
    assert!(Instant::from_secs(2).is_at_or_after(Instant::from_secs(2)));
    assert_eq!(Instant::EPOCH.plus_secs(-1).secs(), -1);
}

#[test]
fn every_request_refusal_code_is_a_stable_string() {
    let mut codes = vec![
        build_code(draft().with_evidence(Vec::new())),
        build_code(draft().with_body(" ")),
        build_code(draft().with_respondent(id("participant", "asker"))),
        build_code(draft().with_expiry(BUILT_AT)),
    ];
    let request = Request::build(draft(), BUILT_AT).expect("the draft is bounded");
    codes.push(refusal_code(request.admits(EXPIRY)));
    codes.push(refusal_code(request.judge_answer(
        &Answer::prose(&request, "no").citing(vec![citation("e-2", 2)]),
        BUILT_AT,
    )));
    assert_eq!(
        codes,
        vec![
            "missing_evidence",
            "empty_body",
            "requester_is_respondent",
            "expiry_not_after",
            "expired",
            "answer_shape_mismatch",
        ]
    );
    for code in codes {
        assert!(!code.is_empty());
        assert!(code.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
    }
}

/// A request that demands no evidence, so the citation checks cannot be explained by the demand.
fn lenient() -> Request {
    Request::build(
        draft().with_answer(AnswerRequirement::verdict(1, false).expect("a requirement")),
        BUILT_AT,
    )
    .expect("the draft is bounded")
}

/// A cited digest is checked whether or not the request demands evidence.
///
/// A request that demands evidence checks that something was cited. That is a different question from
/// whether what was cited is a content address, and a reply citing nonsense passes the first and fails
/// the second - so the second is asked in both cases.
#[test]
fn a_malformed_citation_is_refused_even_when_evidence_is_not_required() {
    let request = lenient();
    let answer = Answer::verdict(&request, "yes").citing(vec![Evidence::new(
        id("evidence", "e-1"),
        "not-a-content-address",
    )]);
    assert_eq!(
        refusal_code(request.judge_answer(&answer, BUILT_AT)),
        "malformed_evidence"
    );
}

/// One digest cited twice is one piece of support counted twice.
#[test]
fn a_duplicate_citation_is_refused_even_when_evidence_is_not_required() {
    let request = lenient();
    let once = citation("e-1", 1);
    let answer = Answer::verdict(&request, "yes").citing(vec![once.clone(), once]);
    assert_eq!(
        refusal_code(request.judge_answer(&answer, BUILT_AT)),
        "duplicate_evidence"
    );
}

/// The same two checks apply to a bid, which is judged by its own path.
#[test]
fn a_malformed_citation_on_a_bid_is_refused() {
    let request = lenient();
    let bid = Bid::new(request.respondent().clone(), 5.0).citing(vec![Evidence::new(
        id("evidence", "e-1"),
        "not-a-content-address",
    )]);
    assert_eq!(
        refusal_code(request.judge_bid(&bid, BUILT_AT)),
        "malformed_evidence"
    );
}

#[test]
fn a_duplicate_citation_on_a_bid_is_refused() {
    let request = lenient();
    let once = citation("e-1", 1);
    let bid = Bid::new(request.respondent().clone(), 5.0).citing(vec![once.clone(), once]);
    assert_eq!(
        refusal_code(request.judge_bid(&bid, BUILT_AT)),
        "duplicate_evidence"
    );
}

/// An answer names the request it answers, so it cannot be judged by another one.
///
/// Without the binding, any request whose shape and range the answer happened to satisfy would accept
/// it, and the same answer could be replayed against every similar request in the story loop.
#[test]
fn an_answer_for_another_request_is_refused() {
    let first = Request::build(draft(), BUILT_AT).expect("the draft is bounded");
    let second = Request::build(draft().with_id(id("request", "r-2")), BUILT_AT)
        .expect("the second draft is bounded");
    let answer = Answer::verdict(&first, "yes").citing(vec![citation("e-2", 2)]);

    assert_eq!(
        refusal_code(second.judge_answer(&answer, BUILT_AT)),
        "answer_for_other_request"
    );
    // The same answer is still accepted by the request it actually names, so the check discriminates
    // between the two requests rather than refusing everything.
    assert!(first.judge_answer(&answer, BUILT_AT).is_ok());
}

/// An answer names its author, so a reply from a party the request did not address is refused.
#[test]
fn an_answer_from_a_party_the_request_did_not_address_is_refused() {
    let request = Request::build(draft(), BUILT_AT).expect("the draft is bounded");
    let answer = Answer::verdict(&request, "yes")
        .authored_by(id("participant", "someone-else"))
        .citing(vec![citation("e-2", 2)]);
    assert_eq!(
        refusal_code(request.judge_answer(&answer, BUILT_AT)),
        "answer_not_from_respondent"
    );
}
