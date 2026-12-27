//! Builders shared by the crate's tests: one decision with every field filled in, the envelope it is
//! filed under, and the two rule outcomes the agreement cases turn on.
//!
//! The values are the ones the reference vectors were recorded from, so a test can compare its answer
//! with a recorded one without also arguing about the inputs.

#![allow(dead_code)]

use shadow_decision_ledger::{
    Agreement, Answer, Archive, Confidence, Decision, Envelope, Prefix, RuleOutcome, Text,
    Threshold, Timestamp, Token, Usage, Verdict,
};

/// The instant every test files its line under.
pub const NOW: &str = "2026-12-26T00:00:00Z";

/// A token, or a panic naming the test that expected one.
pub fn token(text: &str) -> Token {
    Token::parse(text).expect("a token")
}

/// Bounded prose.
pub fn prose(text: &str) -> Text {
    Text::parse(text).expect("prose")
}

/// An instant.
pub fn stamp(text: &str) -> Timestamp {
    Timestamp::parse(text).expect("a timestamp")
}

/// A confidence.
pub fn confidence(value: f64) -> Confidence {
    Confidence::new(value).expect("a confidence")
}

/// A routing prefix.
pub fn prefix(text: &str) -> Prefix {
    Prefix::parse(text).expect("a prefix")
}

/// A threshold.
pub fn threshold(name: &str, value: f64) -> Threshold {
    Threshold::new(token(name), value).expect("a threshold")
}

/// The envelope of the vector case: one tenant, one container, its own archive.
pub fn envelope() -> Envelope {
    Envelope::new(stamp(NOW), token("tenant-a"))
        .with_organization(token("org-a"))
        .with_container(token("api-7"))
        .with_archive(Archive::resolve(Some("bucket-a/shadow/"), None).expect("a prefix"))
}

/// The same envelope with no container, for the cases that do not carry one.
pub fn bare_envelope() -> Envelope {
    Envelope::new(stamp(NOW), token("tenant-a"))
        .with_archive(Archive::resolve(Some("bucket-a/shadow/"), None).expect("a prefix"))
}

/// The decision the vectors were recorded from: every field filled in, the gate would have acted.
pub fn full_decision() -> Decision {
    Decision {
        verdict: Verdict::act("restart").expect("an action label"),
        decision_id: Some(token("dec-0001")),
        state_fingerprint: Some(token("fp-0001")),
        model_version: Some(token("m-1.0.0")),
        questions_version: Some(token("q-1.0.0")),
        reason_code: Some(token("severity_gate")),
        reason_summary: Some(prose("severity is critical")),
        reason_detail_ref: Some(token("detail/dec-0001")),
        failed_checks: vec![token("restart_discards_state")],
        thresholds_applied: vec![threshold("severity", 0.8)],
        would_be_code: Some(token("restart")),
        evaluated: Some(true),
        escalated: Some(false),

        decision_unavailable: Some(false),
        severity: Some(token("critical")),
        fault_class: Some(token("memory_ceiling")),
        severity_confidence: Some(confidence(0.95)),
        class_confidence: Some(confidence(0.98)),
        answers: vec![Answer::new(token("severity"), token("critical"))],
        latency_ms: Some(412),
        usage: Some(Usage {
            input_tokens: 985,
            output_tokens: 180,
        }),
        policy_source: Some(token("tenant-policy")),
        state_mode: Some(token("full")),
    }
}

/// A rule outcome where the rule restarted the service.
pub fn rule_acted() -> RuleOutcome {
    RuleOutcome::from_dispatched(["triggered_remediation_restart"]).expect("a destination")
}

/// A rule outcome where the rule dispatched nothing.
pub fn rule_idle() -> RuleOutcome {
    RuleOutcome::idle()
}

/// A rule outcome with a notification, a restart and a scale.
pub fn rule_mixed() -> RuleOutcome {
    RuleOutcome::from_dispatched([
        "notify",
        "triggered_remediation_restart",
        "triggered_remediation_scale",
    ])
    .expect("destinations")
}

/// How a line records an agreement, as one string the vectors can be compared against.
///
/// `true/null`, `false/gate_withholds`, `false/gate_would_act` or `null/null`: the flag, a slash, and
/// the word the line carries for the disagreement.
pub fn agreement_answer(agreement: Agreement) -> String {
    let flag = match agreement.as_flag() {
        Some(true) => "true",
        Some(false) => "false",
        None => "null",
    };
    format!("{flag}/{}", agreement.disagreement_type().unwrap_or("null"))
}
