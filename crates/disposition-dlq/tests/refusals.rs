//! Every way a record, a reason or a decision can fail to be about anything is a coded refusal.
//!
//! An identifier is compared byte for byte and never normalised, so the only thing this crate can do
//! with a token nothing could key on is refuse it. Each case here names the code a caller routes on.

use disposition_dlq::{DeadLetter, Decision, Disposition, Reason, Refusal, State};

fn reason() -> Reason {
    Reason::new("upstream_timeout").expect("a coded reason")
}

fn record_err(id: &str, outcome: &str, fields: &[(&str, &str)]) -> Refusal {
    DeadLetter::landed(
        id,
        outcome,
        reason(),
        "2026-12-26T10:00:00Z",
        fields.iter().map(|(name, value)| (*name, *value)),
    )
    .expect_err("a refusal")
}

#[test]
fn an_identifier_that_is_empty_is_refused() {
    assert_eq!(
        record_err("", "out-1", &[]),
        Refusal::EmptyField("id".to_owned())
    );
    assert_eq!(
        record_err("out-1", "  ", &[]),
        Refusal::EmptyField("outcome".to_owned())
    );
}

#[test]
fn an_identifier_with_whitespace_or_a_control_character_is_refused() {
    for id in ["out 1", " out-1", "out-1 ", "out\t1", "out\u{7}1"] {
        assert_eq!(
            record_err(id, "out-1", &[]).code(),
            "invalid_token",
            "{id:?} was accepted"
        );
    }
}

#[test]
fn an_identifier_longer_than_the_bound_is_refused() {
    let too_long = "a".repeat(disposition_dlq::IDENTIFIER_MAX_BYTES + 1);
    assert_eq!(record_err(&too_long, "out-1", &[]).code(), "invalid_token");
    // Exactly at the bound is accepted.
    let at_the_bound = "a".repeat(disposition_dlq::IDENTIFIER_MAX_BYTES);
    assert!(
        DeadLetter::landed(
            at_the_bound,
            "out-1",
            reason(),
            "2026-12-26T10:00:00Z",
            [("target", "payments")]
        )
        .is_ok()
    );
}

#[test]
fn a_malformed_instant_is_refused() {
    for instant in ["yesterday", "2026-12-26", "2026-12-26T10:00:00"] {
        let refused = DeadLetter::landed(
            "out-1",
            "out-1",
            reason(),
            instant,
            [("target", "payments")],
        )
        .expect_err("a refusal");
        assert_eq!(refused.code(), "invalid_timestamp", "{instant:?}");
    }
}

#[test]
fn a_reason_code_that_is_not_a_name_is_refused() {
    assert_eq!(
        Reason::new("Upstream Timeout")
            .expect_err("a refusal")
            .code(),
        "invalid_name"
    );
    assert_eq!(
        Reason::new("").expect_err("a refusal").code(),
        "empty_field"
    );
    assert_eq!(
        Reason::detailed("upstream_timeout", " ")
            .expect_err("a refusal")
            .code(),
        "empty_field"
    );
}

#[test]
fn a_field_name_that_is_not_a_name_is_refused() {
    assert_eq!(
        record_err("out-1", "out-1", &[("Target", "payments")]).code(),
        "invalid_name"
    );
}

#[test]
fn a_field_with_no_value_is_refused() {
    assert_eq!(
        record_err("out-1", "out-1", &[("target", "  ")]),
        Refusal::EmptyField("fields.target".to_owned())
    );
}

#[test]
fn a_field_listed_twice_is_refused_rather_than_one_of_the_two_winning() {
    assert_eq!(
        record_err(
            "out-1",
            "out-1",
            &[("target", "payments"), ("target", "billing")]
        ),
        Refusal::DuplicateField("target".to_owned())
    );
}

#[test]
fn a_disposition_about_a_malformed_outcome_or_instant_is_refused() {
    assert_eq!(
        Disposition::new("", Decision::Requeued, "2026-12-26T10:05:00Z")
            .expect_err("a refusal")
            .code(),
        "empty_field"
    );
    assert_eq!(
        Disposition::new("out 1", Decision::Requeued, "2026-12-26T10:05:00Z")
            .expect_err("a refusal")
            .code(),
        "invalid_token"
    );
    assert_eq!(
        Disposition::new("out-1", Decision::Requeued, "10:05")
            .expect_err("a refusal")
            .code(),
        "invalid_timestamp"
    );
}

#[test]
fn the_refusal_codes_do_not_collide_and_the_state_codes_are_distinct() {
    let refusals = [
        Refusal::EmptyField("id".to_owned()),
        Refusal::InvalidToken {
            field: "id".to_owned(),
            token: "a b".to_owned(),
        },
        Refusal::InvalidName {
            kind: "field name".to_owned(),
            name: "Target".to_owned(),
        },
        Refusal::InvalidTimestamp {
            field: "landed_at".to_owned(),
            text: "later".to_owned(),
            problem: "not a timestamp",
        },
        Refusal::DuplicateField("target".to_owned()),
        Refusal::DuplicateRecord("out-1".to_owned()),
        Refusal::OutcomeAlreadyLanded("out-1".to_owned()),
        Refusal::DuplicateDisposition("out-1".to_owned()),
        Refusal::UnknownRecord("out-1".to_owned()),
        Refusal::UnknownOutcome("out-1".to_owned()),
        Refusal::OutcomeAbandoned("out-1".to_owned()),
        Refusal::AttemptExhausted,
        Refusal::EmptyAllowance,
        Refusal::DuplicateAllowance("target".to_owned()),
        Refusal::EmptyNotice,
        Refusal::Conflict,
    ];
    let codes: Vec<&str> = refusals.iter().map(Refusal::code).collect();
    let mut unique = codes.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), codes.len(), "two refusals share a code");
    // A refusal renders as a sentence, and never as an empty one.
    for refusal in &refusals {
        assert!(!refusal.to_string().is_empty());
    }

    assert_ne!(State::Landed.code(), State::Requeued.code());
    assert_eq!(State::Landed.to_string(), "landed");
}
