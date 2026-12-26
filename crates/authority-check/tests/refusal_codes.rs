//! One case per refusal: the code, the words, and the fact that no two codes collide.
//!
//! A refusal is an interface. These cases pin the strings a consumer routes on, because a code that drifts
//! between releases is a routing table that silently stops matching, and that failure shows up as a request
//! that hangs rather than as a test that fails.

use std::collections::BTreeSet;

use authority_check::{Refusal, Standing};

const REFUSALS: [Refusal; 12] = [
    Refusal::EmptyParticipant,
    Refusal::EmptyProcedure,
    Refusal::UnknownParticipant {
        participant: String::new(),
    },
    Refusal::InactiveParticipant {
        participant: String::new(),
        standing: Standing::Suspended,
    },
    Refusal::MissingGrant {
        participant: String::new(),
        procedure: String::new(),
        required: String::new(),
    },
    Refusal::InsufficientGrant {
        participant: String::new(),
        required: String::new(),
        held: Vec::new(),
    },
    Refusal::AttestationUnavailable {
        problem: String::new(),
    },
    Refusal::ActorUnresolved {
        procedure: String::new(),
    },
    Refusal::AmbiguousActor {
        procedure: String::new(),
        rules: Vec::new(),
    },
    Refusal::InvalidRule {
        index: 0,
        problem: "rule actor is empty",
    },
    Refusal::InvalidGrantRule {
        index: 0,
        problem: "grant keyword is empty",
    },
    Refusal::InvalidCommission {
        index: 0,
        problem: "commission id is empty",
    },
];

#[test]
fn every_refusal_has_its_own_code() {
    let codes: BTreeSet<&str> = REFUSALS.iter().map(Refusal::code).collect();
    assert_eq!(
        codes.len(),
        REFUSALS.len(),
        "two refusals share a code: {codes:?}"
    );
}

#[test]
fn the_codes_are_the_ones_a_consumer_routes_on() {
    let expected = [
        "empty_participant",
        "empty_procedure",
        "unknown_participant",
        "inactive_participant",
        "missing_grant",
        "insufficient_grant",
        "attestation_unavailable",
        "actor_unresolved",
        "ambiguous_actor",
        "invalid_rule",
        "invalid_grant_rule",
        "invalid_commission",
    ];
    let actual: Vec<&str> = REFUSALS.iter().map(Refusal::code).collect();
    assert_eq!(actual, expected);
}

#[test]
fn every_refusal_says_what_it_refused() {
    for refusal in REFUSALS {
        let text = refusal.to_string();
        assert!(!text.is_empty(), "{refusal:?} has no message");
        assert!(text.is_ascii(), "{refusal:?} is not ASCII: {text}");
    }
}

#[test]
fn a_refusal_reports_a_source_like_an_error() {
    let refusal = Refusal::UnknownParticipant {
        participant: "participant:stranger".to_owned(),
    };
    let as_error: &dyn std::error::Error = &refusal;
    assert!(as_error.to_string().contains("participant:stranger"));
    assert_eq!(refusal.participant(), Some("participant:stranger"));
    assert_eq!(refusal.procedure(), None);
}

#[test]
fn a_standing_says_which_statuses_it_represents() {
    let all: Vec<&str> = Standing::ALL
        .iter()
        .map(|standing| standing.as_str())
        .collect();
    assert_eq!(all, vec!["active", "suspended", "revoked", "unrecognised"]);
    assert!(Standing::Active.is_active());
    for standing in [
        Standing::Suspended,
        Standing::Revoked,
        Standing::Unrecognised,
    ] {
        assert!(!standing.is_active(), "{standing} must not authorise");
    }
}
