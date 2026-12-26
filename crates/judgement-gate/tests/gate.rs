//! The gate: fail closed, policy wins, shadow cannot act.
//!
//! Ported from the reference's `tests/test_decision_gate.py`, `tests/test_shadow_wiring.py` and
//! `tests/test_questions_loader.py`; `// ported:` notes name the check each test stands in for. Every
//! fixture is inert — no estate names, no real hosts, no credentials.

use std::collections::BTreeMap;
use std::sync::Mutex;

use judgement_gate::questions::QuestionSet;
use judgement_gate::{
    Answer, AuthorizationReason, Error, Gate, JudgeClient, JudgeError, JudgeRequest, JudgeResponse,
    Policy, ReasonCode, RemediationRequest, Usage, authorize_remediation, content_address,
    decision_id,
};
use serde_json::{Value as Json, json};

const MODEL: &str = "gate-model-1.13.0";

fn envelope(raw_message: &str) -> Json {
    json!({
        "tenant_id": "tenant-a",
        "org_id": "org-a",
        "severity": "critical",
        "is_error": true,
        "tenant": {"id": "tenant-a", "environment": "production"},
        "event_meta": {
            "is_error": true,
            "severity": "critical",
            "status_code": 500,
            "stream": "stderr",
            "raw_message": raw_message,
            "timestamp": "2026-01-02T03:04:05Z"
        },
        "host_meta": {"container": "workload-a", "hostname": "host-a"}
    })
}

/// The question set. Wording is inert and, as the loader requires, never names its own id.
fn questions() -> QuestionSet {
    QuestionSet::from_json(&json!({
        "version": "v1",
        "model": MODEL,
        "questions": {
            "fault_class": {
                "type": "choice",
                "purpose": "route the event into the taxonomy",
                "instructions": "What kind of runtime fault does this entry describe?",
                "criteria": {
                    "memory_ceiling": "memory exhaustion",
                    "connection_exhaustion": "database or connection-pool failure",
                    "unclassified": "fits none of the categories above"
                },
                "no_match_option": "unclassified"
            },
            "severity": {
                "type": "choice",
                "instructions": "How bad is this for the customers?",
                "criteria": {
                    "critical": "customers cannot use the service",
                    "error": "degraded but serving",
                    "warning": "internal only",
                    "not_an_incident": "routine"
                },
                "no_match_option": "not_an_incident"
            },
            "is_transient": {
                "type": "noul",
                "instructions": "Would this clear without an operator?",
                "criteria": {"true": "self-correcting", "false": "persists until fixed"}
            },
            "restart_would_help": {
                "type": "noul",
                "instructions": "Would a fresh process start plausibly resolve this?"
            },
            "restart_discards_state": {
                "type": "noul",
                "instructions": "Would starting again risk unsaved work?"
            }
        }
    }))
    .expect("the question set is valid")
}

fn policy(gate_over: Json) -> Policy {
    let mut gate = json!({
        "enabled": true,
        "model": MODEL,
        "state_mode": "sanitized_content",
        "questions_version": "v1",
        "thresholds": {
            "restart_container": {
                "min_severity_confidence": 0.90,
                "min_restart_would_help": 0.85,
                "max_restart_discards_state": 0.15
            }
        },
        "on_low_confidence": "escalate"
    });
    if let (Some(target), Some(over)) = (gate.as_object_mut(), gate_over.as_object()) {
        for (key, value) in over {
            target.insert(key.clone(), value.clone());
        }
    }
    Policy::from_json(&json!({
        "tenant_id": "tenant-a",
        "auto_remediation": {
            "enabled": true,
            "target_action": "restart_container",
            "max_restarts_per_hour": 3
        },
        "decision_gate": gate
    }))
    .expect("the policy is valid")
}

fn answers_with(
    severity_confidence: f64,
    help: f64,
    discards: f64,
    severity: &str,
) -> BTreeMap<String, Answer> {
    let mut answers = BTreeMap::new();
    answers.insert(
        "fault_class".to_owned(),
        Answer::Choice {
            choice: "memory_ceiling".to_owned(),
            confidence: Some(0.98),
            probabilities: BTreeMap::from([("memory_ceiling".to_owned(), 0.98)]),
        },
    );
    answers.insert(
        "severity".to_owned(),
        Answer::Choice {
            choice: severity.to_owned(),
            confidence: Some(severity_confidence),
            probabilities: BTreeMap::from([(severity.to_owned(), severity_confidence)]),
        },
    );
    answers.insert("is_transient".to_owned(), Answer::Noul { noul: Some(0.2) });
    answers.insert(
        "restart_would_help".to_owned(),
        Answer::Noul { noul: Some(help) },
    );
    answers.insert(
        "restart_discards_state".to_owned(),
        Answer::Noul {
            noul: Some(discards),
        },
    );
    answers
}

fn answers() -> BTreeMap<String, Answer> {
    answers_with(0.95, 0.91, 0.08, "critical")
}

#[derive(Default)]
struct StubClient {
    response: Option<JudgeResponse>,
    failure: Option<JudgeError>,
    calls: Mutex<Vec<JudgeRequest>>,
}

impl StubClient {
    fn answering(answers: BTreeMap<String, Answer>) -> Self {
        Self {
            response: Some(JudgeResponse {
                answers,
                model: Some(MODEL.to_owned()),
                usage: Usage {
                    input_tokens: Some(985),
                    output_tokens: Some(180),
                },
            }),
            failure: None,
            calls: Mutex::new(Vec::new()),
        }
    }

    fn failing(failure: JudgeError) -> Self {
        Self {
            response: None,
            failure: Some(failure),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn with_model(mut self, model: Option<&str>) -> Self {
        if let Some(response) = self.response.as_mut() {
            response.model = model.map(str::to_owned);
        }
        self
    }

    fn call_count(&self) -> usize {
        self.calls.lock().expect("calls").len()
    }

    fn last_state(&self) -> Option<Json> {
        self.calls
            .lock()
            .expect("calls")
            .last()
            .map(|call| call.state.clone())
    }
}

impl JudgeClient for StubClient {
    fn judge(&self, request: &JudgeRequest) -> Result<JudgeResponse, JudgeError> {
        self.calls.lock().expect("calls").push(request.clone());
        match (&self.response, &self.failure) {
            (Some(response), _) => Ok(response.clone()),
            (None, Some(failure)) => Err(failure.clone()),
            (None, None) => Err(JudgeError::Other {
                message: "no stub response".to_owned(),
                request_id: None,
            }),
        }
    }
}

fn run_with(client: &StubClient, policy: &Policy, shadow: bool) -> judgement_gate::Decision {
    Gate::new(&questions(), client)
        .evaluate(&envelope("fatal: runtime: out of memory"), policy, shadow)
        .expect("a decision")
}

fn run(
    answers: BTreeMap<String, Answer>,
    gate_over: Json,
) -> (StubClient, judgement_gate::Decision) {
    let client = StubClient::answering(answers);
    let decision = run_with(&client, &policy(gate_over), false);
    (client, decision)
}

fn passing() -> (StubClient, judgement_gate::Decision) {
    run(answers(), json!({}))
}

// --- the happy path ----------------------------------------------------------

// ported: test_decision_gate.py "the happy path proposes, it does not act"
#[test]
fn a_passing_judgement_proposes_the_policys_action() {
    let (client, decision) = passing();
    assert_eq!(
        decision.action(),
        "restart_container",
        "the policy's action"
    );
    assert!(decision.evaluated);
    assert!(!decision.escalated);
    assert_eq!(decision.reason_code, Some(ReasonCode::ThresholdsSatisfied));
    assert!(decision.failed_checks.is_empty());
    assert_eq!(decision.severity.as_deref(), Some("critical"));
    assert_eq!(decision.fault_class.as_deref(), Some("memory_ceiling"));
    assert_eq!(decision.reported_severity.as_deref(), Some("critical"));
    assert_eq!(decision.model_version.as_deref(), Some(MODEL));
    assert_eq!(decision.questions_version.as_deref(), Some("v1"));
    assert_eq!(decision.state_mode.as_deref(), Some("sanitized_content"));
    assert_eq!(decision.usage.input_tokens, Some(985));
    assert_eq!(decision.usage.output_tokens, Some(180));
    assert!(!decision.decision_unavailable);
    assert!(decision.state_fingerprint.is_some());
    assert!(decision.decision_id.is_some());
    assert_eq!(client.call_count(), 1, "exactly one call");

    // The state the client saw is the derived state, and it is not the envelope.
    let state = client.last_state().expect("a state");
    assert!(state.get("sanitized_preview").is_some());
    assert!(
        state.get("event_meta").is_none(),
        "the envelope did not travel"
    );
    assert!(state.get("raw_message").is_none());

    // A yes/no answer carries no invented confidence; a choice keeps its distribution.
    let raw = &decision.raw_answers;
    assert!(
        raw["restart_would_help"].get("confidence").is_none(),
        "no invented confidence: {:?}",
        raw["restart_would_help"]
    );
    assert_eq!(
        raw["fault_class"]["probabilities"]["memory_ceiling"],
        json!(0.98)
    );
}

// --- thresholds only withhold ------------------------------------------------

// ported: test_decision_gate.py "low restart_would_help withholds the action"
#[test]
fn a_low_restart_would_help_withholds_and_escalates() {
    let (_, decision) = run(answers_with(0.95, 0.5, 0.08, "critical"), json!({}));
    assert_eq!(decision.action(), "none");
    assert!(decision.escalated);
    assert_eq!(decision.reason_code, Some(ReasonCode::ThresholdFailed));
    assert_eq!(decision.failed_checks.len(), 1);
    let check = &decision.failed_checks[0];
    assert_eq!(check.check, "min_restart_would_help");
    assert_eq!(check.actual, json!(0.5));
    assert_eq!(check.threshold, json!(0.85));
    assert_eq!(check.comparison, "lt");
    assert!(
        decision.reason_summary.contains("0.5") && decision.reason_summary.contains("0.85"),
        "{}",
        decision.reason_summary
    );
}

// ported: test_decision_gate.py "high restart_discards_state withholds the action"
#[test]
fn a_high_discards_value_withholds_with_a_gt_comparison() {
    let (_, decision) = run(answers_with(0.95, 0.91, 0.4, "critical"), json!({}));
    assert_eq!(decision.action(), "none");
    assert_eq!(
        decision.failed_checks[0].check,
        "max_restart_discards_state"
    );
    assert_eq!(decision.failed_checks[0].comparison, "gt");
}

// ported: test_decision_gate.py "low severity confidence withholds the action"
#[test]
fn a_low_severity_confidence_withholds_with_an_lt_comparison() {
    let (_, decision) = run(answers_with(0.5, 0.99, 0.01, "critical"), json!({}));
    assert_eq!(decision.action(), "none");
    assert_eq!(decision.failed_checks[0].check, "min_severity_confidence");
    assert_eq!(decision.failed_checks[0].comparison, "lt");
}

// ported: test_decision_gate.py "a non-actionable severity withholds the action"
#[test]
fn a_severity_outside_the_allowance_is_withheld_and_named() {
    let (_, decision) = run(answers_with(0.99, 0.99, 0.0, "warning"), json!({}));
    assert_eq!(decision.action(), "none");
    assert_eq!(decision.reason_code, Some(ReasonCode::SeverityNotPermitted));
    assert_eq!(decision.failed_checks.len(), 1);
    assert_eq!(decision.failed_checks[0].check, "allowed_severities");
    assert_eq!(decision.failed_checks[0].comparison, "not_in");
    assert_eq!(decision.failed_checks[0].actual, json!("warning"));
}

// ported: test_decision_gate.py "severity outside the policy's allowance is withheld"
#[test]
fn a_narrowed_allowance_is_applied() {
    // The model says critical and every threshold passes; the policy permits only `error`. The judgement
    // cannot grant what the policy refuses.
    let (_, decision) = run(
        answers_with(0.99, 0.99, 0.0, "critical"),
        json!({"allowed_severities": ["error"]}),
    );
    assert_eq!(decision.action(), "none");
    assert_eq!(decision.reason_code, Some(ReasonCode::SeverityNotPermitted));
    assert_eq!(
        decision.failed_checks[0].threshold,
        json!(["error"]),
        "the refusal names what the policy allows"
    );
}

#[test]
fn a_threshold_can_never_grant_what_a_stricter_threshold_refuses() {
    // The property, over a grid: whenever the gate proposes an action, every declared threshold passed.
    let mut acted = 0;
    for severity_confidence in [0.0, 0.5, 0.89, 0.9, 0.95, 1.0] {
        for help in [0.0, 0.5, 0.84, 0.85, 0.9, 1.0] {
            for discards in [0.0, 0.14, 0.15, 0.16, 1.0] {
                let (_, decision) = run(
                    answers_with(severity_confidence, help, discards, "critical"),
                    json!({}),
                );
                let should_pass = severity_confidence >= 0.90 && help >= 0.85 && discards <= 0.15;
                if should_pass {
                    assert_eq!(
                        decision.action(),
                        "restart_container",
                        "conf={severity_confidence} help={help} discards={discards}"
                    );
                    acted += 1;
                } else {
                    assert_eq!(
                        decision.action(),
                        "none",
                        "conf={severity_confidence} help={help} discards={discards} should have been withheld"
                    );
                }
                // And never the other way round: an action always comes with no failed checks.
                if decision.action() != "none" {
                    assert!(decision.failed_checks.is_empty());
                    assert_eq!(decision.reason_code, Some(ReasonCode::ThresholdsSatisfied));
                }
            }
        }
    }
    assert!(acted > 0, "the grid exercised the granting branch");
}

// --- configuration blocks ----------------------------------------------------

// ported: test_decision_gate.py "remediation disabled by policy: action none"
#[test]
fn remediation_disabled_by_policy_proposes_nothing() {
    let client = StubClient::answering(answers());
    let mut raw = json!({
        "tenant_id": "tenant-a",
        "auto_remediation": {"enabled": false, "target_action": "restart_container"},
        "decision_gate": {"enabled": true, "model": MODEL, "state_mode": "structured_only"}
    });
    let policy = Policy::from_json(&raw).expect("a policy");
    let decision = run_with(&client, &policy, false);
    assert_eq!(decision.action(), "none");
    assert_eq!(
        decision.reason_code,
        Some(ReasonCode::RemediationNotEnabledByPolicy)
    );
    assert_eq!(client.call_count(), 0, "no judgement was needed");

    // An enabled block with no action is not permission either.
    raw["auto_remediation"]["enabled"] = json!(true);
    raw["auto_remediation"]["target_action"] = json!("none");
    let policy = Policy::from_json(&raw).expect("a policy");
    let decision = run_with(&client, &policy, false);
    assert_eq!(decision.action(), "none");
    assert_eq!(
        decision.reason_code,
        Some(ReasonCode::RemediationNotEnabledByPolicy)
    );
}

#[test]
fn no_thresholds_declared_proposes_nothing() {
    let client = StubClient::answering(answers());
    let policy = policy(json!({"thresholds": {}}));
    let decision = run_with(&client, &policy, false);
    assert_eq!(decision.action(), "none");
    assert_eq!(decision.reason_code, Some(ReasonCode::NoThresholdsDeclared));
    assert_eq!(client.call_count(), 0);
}

#[test]
fn a_gate_that_is_off_judges_nothing() {
    let client = StubClient::answering(answers());
    let policy = policy(json!({"enabled": false}));
    let decision = run_with(&client, &policy, false);
    assert_eq!(decision.action(), "none");
    assert_eq!(decision.reason_code, Some(ReasonCode::GateDisabled));
    assert!(!decision.evaluated);
    assert_eq!(client.call_count(), 0);
}

#[test]
fn a_missing_state_mode_is_a_refusal() {
    let client = StubClient::answering(answers());
    let mut raw = json!({
        "tenant_id": "tenant-a",
        "auto_remediation": {"enabled": true, "target_action": "restart_container"},
        "decision_gate": {"enabled": true, "model": MODEL,
            "thresholds": {"restart_container": {"min_severity_confidence": 0.9}}}
    });
    let policy = Policy::from_json(&raw).expect("a policy");
    let decision = run_with(&client, &policy, false);
    assert_eq!(decision.reason_code, Some(ReasonCode::StateModeNotDeclared));
    assert_eq!(client.call_count(), 0);

    // An unknown mode is not read as either one.
    raw["decision_gate"]["state_mode"] = json!("everything");
    let policy = Policy::from_json(&raw).expect("a policy");
    let decision = run_with(&client, &policy, false);
    assert_eq!(decision.reason_code, Some(ReasonCode::StateError));
    assert!(decision.decision_unavailable);
    assert_eq!(client.call_count(), 0);
}

// ported: test_decision_gate.py "GateError is raised for an alias model"
#[test]
fn an_unpinned_model_is_a_configuration_error() {
    let client = StubClient::answering(answers());
    for model in [json!("gate-model-latest"), json!(null)] {
        let mut raw = json!({
            "tenant_id": "tenant-a",
            "auto_remediation": {"enabled": true, "target_action": "restart_container"},
            "decision_gate": {"enabled": true, "state_mode": "structured_only",
                "thresholds": {"restart_container": {"min_severity_confidence": 0.9}}}
        });
        raw["decision_gate"]["model"] = model;
        let policy = Policy::from_json(&raw).expect("a policy");
        match Gate::new(&questions(), &client).evaluate(&envelope("x"), &policy, false) {
            Err(Error { detail }) => assert!(detail.contains("pin a version"), "{detail}"),
            Ok(decision) => panic!("expected a configuration error: {decision:?}"),
        }
    }
    assert_eq!(client.call_count(), 0);
}

// --- service failures --------------------------------------------------------

// ported: test_decision_gate.py "timeout code is specific" and friends
#[test]
fn every_service_failure_fails_closed_with_its_own_code() {
    for (failure, expected) in [
        (JudgeError::Timeout, ReasonCode::GateTimeout),
        (JudgeError::Connection, ReasonCode::GateConnectionError),
        (JudgeError::RateLimited, ReasonCode::GateRateLimited),
        (
            JudgeError::Authentication,
            ReasonCode::GateAuthenticationError,
        ),
        (JudgeError::BadRequest, ReasonCode::GateBadRequest),
        (
            JudgeError::Service {
                message: "internal error".to_owned(),
                request_id: Some("req-7".to_owned()),
            },
            ReasonCode::GateError,
        ),
    ] {
        let client = StubClient::failing(failure.clone());
        let decision = run_with(&client, &policy(json!({})), false);
        assert_eq!(decision.action(), "none", "{failure:?}");
        assert_eq!(decision.reason_code, Some(expected), "{failure:?}");
        assert!(decision.decision_unavailable, "{failure:?}");
        assert!(
            decision.reason_summary.contains(expected.as_str()),
            "{}",
            decision.reason_summary
        );
    }
}

#[test]
fn a_request_id_is_carried_but_never_invented() {
    let client = StubClient::failing(JudgeError::Service {
        message: "internal error".to_owned(),
        request_id: Some("req-7".to_owned()),
    });
    let decision = run_with(&client, &policy(json!({})), false);
    assert_eq!(decision.request_id.as_deref(), Some("req-7"));

    let client = StubClient::failing(JudgeError::Timeout);
    let decision = run_with(&client, &policy(json!({})), false);
    assert_eq!(decision.request_id, None);
}

// ported: test_decision_gate.py "a missing answer fails closed"
#[test]
fn a_missing_answer_fails_closed() {
    let mut partial = answers();
    partial.remove("restart_discards_state");
    let (_, decision) = run(partial, json!({}));
    assert_eq!(decision.action(), "none");
    assert_eq!(decision.reason_code, Some(ReasonCode::MissingAnswer));
    assert!(decision.decision_unavailable);
    assert!(
        decision.reason_summary.contains("restart_discards_state"),
        "{}",
        decision.reason_summary
    );
}

#[test]
fn a_question_set_that_cannot_answer_the_gate_is_a_refusal_not_a_call() {
    let client = StubClient::answering(answers());
    let thin = QuestionSet::from_json(&json!({
        "version": "v1",
        "questions": {
            "severity": {
                "type": "choice",
                "instructions": "How bad is this?",
                "criteria": {"critical": "cannot use", "routine": "fine"},
                "no_match_option": "routine"
            }
        }
    }))
    .expect("a valid but insufficient set");
    let decision = Gate::new(&thin, &client)
        .evaluate(&envelope("x"), &policy(json!({})), false)
        .expect("a decision");
    assert_eq!(decision.reason_code, Some(ReasonCode::MissingAnswer));
    assert_eq!(client.call_count(), 0, "no call the gate could not use");
}

// --- shadow ------------------------------------------------------------------

// ported: test_shadow_wiring.py "no shadow decision contains an action"
#[test]
fn shadow_can_never_act_whatever_the_scores() {
    // Every case that would act, and every case that would not: the action is always none and the verdict
    // is always on would_be_action.
    let cases = [
        (answers_with(0.99, 0.99, 0.0, "critical"), "would act"),
        (
            answers_with(0.99, 0.0, 1.0, "critical"),
            "would be withheld",
        ),
        (
            answers_with(0.99, 0.99, 0.0, "warning"),
            "severity not permitted",
        ),
    ];
    for (answers, label) in cases {
        let client = StubClient::answering(answers);
        let decision = run_with(&client, &policy(json!({})), true);
        assert_eq!(decision.action(), "none", "{label}");
        assert!(
            !decision.escalated,
            "{label}: shadow never escalates either"
        );
        assert_eq!(
            decision.reason_code,
            Some(ReasonCode::ShadowMode),
            "{label}"
        );
        assert!(
            decision.would_be_action.is_some() && decision.would_be_code.is_some(),
            "{label}: the verdict is recorded"
        );
        assert!(
            decision.reason_summary.contains(&format!(
                "would_be={}",
                decision.would_be_action.clone().unwrap()
            )),
            "{label}: {}",
            decision.reason_summary
        );
    }
}

// ported: test_shadow_wiring.py "some lines record what the gate would have done"
#[test]
fn shadow_records_the_verdict_it_would_have_reached() {
    let client = StubClient::answering(answers());
    let decision = run_with(&client, &policy(json!({})), true);
    assert_eq!(
        decision.would_be_action.as_deref(),
        Some("restart_container")
    );
    assert_eq!(
        decision.would_be_code,
        Some(ReasonCode::ThresholdsSatisfied)
    );

    let client = StubClient::answering(answers_with(0.1, 0.99, 0.0, "critical"));
    let decision = run_with(&client, &policy(json!({})), true);
    assert_eq!(decision.would_be_action.as_deref(), Some("none"));
    assert_eq!(decision.would_be_code, Some(ReasonCode::ThresholdFailed));
}

// ported: test_shadow_wiring.py "the gate withholds where the rule restarts"
#[test]
fn shadow_evaluates_a_tenant_that_never_remediates() {
    // A disabled gate or a policy with no remediation is exactly what a shadow period is for: the judgement
    // is recorded, and nothing is permitted.
    let client = StubClient::answering(answers());
    let mut raw = json!({
        "tenant_id": "tenant-a",
        "auto_remediation": {"enabled": false},
        "decision_gate": {"enabled": false, "model": MODEL, "state_mode": "structured_only"}
    });
    let policy = Policy::from_json(&raw).expect("a policy");
    let decision = run_with(&client, &policy, true);
    assert!(decision.evaluated, "shadow evaluated anyway");
    assert_eq!(decision.action(), "none");
    assert_eq!(
        decision.would_be_code,
        Some(ReasonCode::RemediationNotEnabledByPolicy)
    );

    // With a real judgement available the would-be verdict is the action itself, still not taken.
    raw["auto_remediation"] = json!({"enabled": true, "target_action": "restart_container"});
    raw["decision_gate"]["thresholds"] =
        json!({"restart_container": {"min_severity_confidence": 0.5}});
    let policy = Policy::from_json(&raw).expect("a policy");
    let decision = run_with(&client, &policy, true);
    assert_eq!(
        decision.would_be_action.as_deref(),
        Some("restart_container")
    );
    assert_eq!(decision.action(), "none");
}

#[test]
fn a_shadow_decision_cannot_authorize_a_remediation() {
    // The second gate, and the one that actually fires: a shadow decision asks for an action it does not
    // carry, so the authorization refuses even when every other check passes.
    let client = StubClient::answering(answers());
    let policy = policy(json!({}));
    let shadow = run_with(&client, &policy, true);
    let authorization = authorize_remediation(
        &policy,
        &RemediationRequest {
            decision: &shadow,
            reported_severity: Some("critical"),
            restarts_this_hour: 0,
            hysteresis_suppressed: false,
        },
    );
    assert!(!authorization.fire);
    assert_eq!(authorization.reason, AuthorizationReason::GateWithheld);
    assert_eq!(authorization.action, "none");
}

// --- the record --------------------------------------------------------------

#[test]
fn a_long_explanation_is_bounded_and_content_addressed() {
    let client = StubClient::answering(answers_with(0.0, 0.0, 1.0, "warning"));
    let decision = run_with(&client, &policy(json!({})), false);
    assert!(
        decision.reason_summary.chars().count() <= judgement_gate::MAX_REASON_SUMMARY,
        "{}",
        decision.reason_summary
    );
    assert!(
        decision.reason_summary.ends_with("..."),
        "{}",
        decision.reason_summary
    );
    let full = decision
        .detail()
        .expect("the full text is kept on the record");
    let reference = decision
        .reason_detail_ref
        .as_deref()
        .expect("and referenced by content address");
    assert!(reference.starts_with("artifact://sha256/"), "{reference}");
    assert_eq!(reference.len(), "artifact://sha256/".len() + 64);

    // The envelope carries the pointer; the record carries the prose.
    let envelope = decision.envelope();
    assert!(envelope.get("reason_detail_full").is_none(), "{envelope}");
    assert_eq!(
        envelope["reason_detail_ref"],
        json!(reference),
        "the pointer survives the wire"
    );
    let record = decision.record();
    assert_eq!(record["reason_detail_full"], json!(full));
    assert_eq!(record["action"], json!("none"));
    assert!(content_address(full).eq(reference));
}

#[test]
fn a_decision_id_is_stable_and_takes_the_window() {
    let thresholds = BTreeMap::from([("min_severity_confidence".to_owned(), 0.9)]);
    let one = decision_id("fp", &thresholds, MODEL, "v1", None);
    let two = decision_id("fp", &thresholds, MODEL, "v1", None);
    assert_eq!(one, two);
    assert_eq!(one.len(), 16);
    assert_ne!(one, decision_id("fp", &thresholds, MODEL, "v2", None));
    assert_ne!(one, decision_id("fp", &thresholds, MODEL, "v1", Some(7)));
}

// --- a score that is not a probability ---------------------------------------

fn with_score(field: &str, value: Option<f64>) -> BTreeMap<String, Answer> {
    let mut answers = answers_with(0.95, 0.91, 0.08, "critical");
    match field {
        "min_severity_confidence" => {
            answers.insert(
                "severity".to_owned(),
                Answer::Choice {
                    choice: "critical".to_owned(),
                    confidence: value,
                    probabilities: BTreeMap::new(),
                },
            );
        }
        "min_restart_would_help" => {
            answers.insert(
                "restart_would_help".to_owned(),
                Answer::Noul { noul: value },
            );
        }
        "max_restart_discards_state" => {
            answers.insert(
                "restart_discards_state".to_owned(),
                Answer::Noul { noul: value },
            );
        }
        _ => {
            answers.insert("is_transient".to_owned(), Answer::Noul { noul: value });
        }
    }
    answers
}

fn every_threshold() -> Json {
    json!({"thresholds": {"restart_container": {
        "min_severity_confidence": 0.9,
        "min_restart_would_help": 0.85,
        "max_restart_discards_state": 0.15,
        "min_is_transient": 0.5
    }}})
}

#[test]
fn a_score_that_is_not_a_probability_cannot_pass_a_threshold() {
    // `NaN < minimum` is false, and 7.0 clears any minimum: both would have passed the comparison and
    // granted the action. A value outside [0, 1] is not a score, so it fails the check it is put to.
    for field in [
        "min_severity_confidence",
        "min_restart_would_help",
        "max_restart_discards_state",
        "min_is_transient",
    ] {
        for value in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            7.0,
            -5.0,
            1.0001,
        ] {
            let (_, decision) = run(with_score(field, Some(value)), every_threshold());
            assert_eq!(decision.action(), "none", "{field} accepted {value}");
            assert_eq!(
                decision.reason_code,
                Some(ReasonCode::ThresholdFailed),
                "{field} = {value}"
            );
            let named = decision
                .failed_checks
                .iter()
                .find(|check| check.check == field)
                .unwrap_or_else(|| {
                    panic!(
                        "{field} = {value} was not named: {:?}",
                        decision.failed_checks
                    )
                });
            assert_eq!(named.comparison, "invalid", "{field} = {value}");
        }
    }
}

#[test]
fn a_declared_threshold_with_no_answer_withholds() {
    // Silence is not a pass: a policy that asks about transience and gets no answer cannot conclude that
    // the condition clears on its own.
    let (_, decision) = run(with_score("min_is_transient", None), every_threshold());
    assert_eq!(decision.action(), "none");
    let named = decision
        .failed_checks
        .iter()
        .find(|check| check.check == "min_is_transient")
        .expect("the missing answer is named");
    assert_eq!(named.actual, Json::Null);
    assert_eq!(named.comparison, "invalid");
}

#[test]
fn a_threshold_that_is_not_a_probability_is_a_configuration_error() {
    // Straight at the struct, bypassing the parser: an invalid threshold cannot be applied, so the gate
    // refuses rather than deciding on a comparison it cannot evaluate.
    let client = StubClient::answering(answers());
    for bad in [f64::NAN, f64::INFINITY, 7.0, -0.5] {
        let mut broken = policy(json!({}));
        broken.gate.thresholds.insert(
            "restart_container".to_owned(),
            judgement_gate::Thresholds {
                min_severity_confidence: Some(bad),
                ..judgement_gate::Thresholds::default()
            },
        );
        match Gate::new(&questions(), &client).evaluate(&envelope("x"), &broken, false) {
            Err(Error { detail }) => {
                assert!(detail.contains("[0, 1]"), "{bad}: {detail}");
            }
            Ok(decision) => panic!("{bad} was applied: {decision:?}"),
        }
    }
    assert_eq!(client.call_count(), 0);
}

// --- the pins are enforced, not just recorded --------------------------------

#[test]
fn a_policy_pinned_to_another_question_version_does_not_act() {
    let client = StubClient::answering(answers());
    let mut raw = json!({
        "version": "v9",
        "model": MODEL,
        "questions": {
            "fault_class": {"type": "choice", "instructions": "What kind of fault is this?",
                "criteria": {"memory_ceiling": "memory", "unclassified": "none of these"},
                "no_match_option": "unclassified"},
            "severity": {"type": "choice", "instructions": "How bad is this?",
                "criteria": {"critical": "cannot use", "not_an_incident": "routine"},
                "no_match_option": "not_an_incident"},
            "restart_would_help": {"type": "noul", "instructions": "Would a fresh start help?"},
            "restart_discards_state": {"type": "noul", "instructions": "Would it lose work?"}
        }
    })
    .clone();
    let other = QuestionSet::from_json(&raw).expect("a valid set at another version");
    assert_eq!(other.version, "v9");

    let decision = Gate::new(&other, &client)
        .evaluate(
            &envelope("x"),
            &policy(json!({"questions_version": "v1"})),
            false,
        )
        .expect("a decision");
    assert_eq!(decision.action(), "none");
    assert_eq!(
        decision.reason_code,
        Some(ReasonCode::QuestionsVersionMismatch)
    );
    assert!(
        decision.reason_summary.contains("v9"),
        "{}",
        decision.reason_summary
    );
    assert_eq!(client.call_count(), 0, "a mismatched set is not sent");

    // With the version matching, the same set judges normally.
    raw["version"] = json!("v1");
    let same = QuestionSet::from_json(&raw).expect("the same set at v1");
    let decision = Gate::new(&same, &client)
        .evaluate(&envelope("x"), &policy(json!({})), false)
        .expect("a decision");
    assert_eq!(client.call_count(), 1);
    assert_eq!(decision.action(), "restart_container");
}

#[test]
fn a_service_that_answers_with_another_model_is_refused() {
    for reported in ["other-model-9.9.9", "gate-model-latest", ""] {
        let client = StubClient::answering(answers()).with_model(Some(reported));
        let decision = run_with(&client, &policy(json!({})), false);
        assert_eq!(decision.action(), "none", "'{reported}' acted");
        assert_eq!(
            decision.reason_code,
            Some(ReasonCode::ModelVersionMismatch),
            "'{reported}'"
        );
        assert!(decision.decision_unavailable, "'{reported}'");
        assert!(
            decision.reason_summary.contains(MODEL),
            "the refusal names the pinned model: {}",
            decision.reason_summary
        );
    }
}

#[test]
fn a_service_that_names_no_model_is_recorded_as_the_pinned_one() {
    // Absence is not a mismatch: the pin stands, and the record says what was asked for.
    let client = StubClient::answering(answers()).with_model(None);
    let decision = run_with(&client, &policy(json!({})), false);
    assert_eq!(decision.action(), "restart_container");
    assert_eq!(decision.model_version.as_deref(), Some(MODEL));
}

#[test]
fn the_record_carries_the_pins() {
    let (_, decision) = passing();
    let record = decision.record();
    assert_eq!(record["model_version"], json!(MODEL));
    assert_eq!(record["questions_version"], json!("v1"));
    assert_eq!(record["state_mode"], json!("sanitized_content"));
    assert_eq!(record["action"], json!("restart_container"));
    assert!(
        record.get("latency_ms").is_none(),
        "a clock is not a judgement"
    );
}

// --- the second gate ---------------------------------------------------------

#[test]
fn a_passing_decision_within_budget_is_authorized() {
    let (_, decision) = passing();
    let policy = policy(json!({}));
    let authorization = authorize_remediation(
        &policy,
        &RemediationRequest {
            decision: &decision,
            reported_severity: Some("critical"),
            restarts_this_hour: 0,
            hysteresis_suppressed: false,
        },
    );
    assert!(authorization.fire);
    assert_eq!(authorization.action, "restart_container");
    assert_eq!(authorization.reason, AuthorizationReason::Authorized);
}

#[test]
fn every_withholding_condition_is_named() {
    let (_, passing_decision) = passing();
    let policy = policy(json!({}));
    let cases: Vec<(RemediationRequest<'_>, AuthorizationReason)> = vec![
        (
            RemediationRequest {
                decision: &passing_decision,
                reported_severity: Some("warning"),
                restarts_this_hour: 0,
                hysteresis_suppressed: false,
            },
            AuthorizationReason::ReportedSeverityNotCritical,
        ),
        (
            RemediationRequest {
                decision: &passing_decision,
                reported_severity: Some("critical"),
                restarts_this_hour: 3,
                hysteresis_suppressed: false,
            },
            AuthorizationReason::BudgetExhausted,
        ),
        (
            RemediationRequest {
                decision: &passing_decision,
                reported_severity: Some("critical"),
                restarts_this_hour: 0,
                hysteresis_suppressed: true,
            },
            AuthorizationReason::HysteresisSuppressed,
        ),
    ];
    for (request, expected) in cases {
        let authorization = authorize_remediation(&policy, &request);
        assert!(!authorization.fire, "{expected:?}");
        assert_eq!(authorization.reason, expected);
        assert_eq!(authorization.action, "none");
    }
}

#[test]
fn a_missing_cap_is_not_an_unlimited_budget() {
    let (_, decision) = passing();
    let policy = Policy::from_json(&json!({
        "tenant_id": "tenant-a",
        "auto_remediation": {"enabled": true, "target_action": "restart_container"},
        "decision_gate": {"enabled": true, "model": MODEL, "state_mode": "structured_only",
            "thresholds": {"restart_container": {"min_severity_confidence": 0.9}}}
    }))
    .expect("a policy");
    assert_eq!(policy.max_restarts_per_hour, None);
    let authorization = authorize_remediation(
        &policy,
        &RemediationRequest {
            decision: &decision,
            reported_severity: Some("critical"),
            restarts_this_hour: 0,
            hysteresis_suppressed: false,
        },
    );
    assert!(!authorization.fire);
    assert_eq!(authorization.reason, AuthorizationReason::BudgetExhausted);
}

#[test]
fn policy_withholds_an_action_the_judgement_permitted() {
    let (_, decision) = passing();
    let policy = Policy::from_json(&json!({
        "tenant_id": "tenant-a",
        "auto_remediation": {"enabled": false, "target_action": "restart_container", "max_restarts_per_hour": 3},
        "decision_gate": {"enabled": true, "model": MODEL, "state_mode": "structured_only",
            "thresholds": {"restart_container": {"min_severity_confidence": 0.9}}}
    }))
    .expect("a policy");
    let authorization = authorize_remediation(
        &policy,
        &RemediationRequest {
            decision: &decision,
            reported_severity: Some("critical"),
            restarts_this_hour: 0,
            hysteresis_suppressed: false,
        },
    );
    assert!(!authorization.fire);
    assert_eq!(authorization.reason, AuthorizationReason::PolicyWithheld);
}
