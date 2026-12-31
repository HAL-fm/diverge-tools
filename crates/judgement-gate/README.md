# judgement-gate

Typed judgement in, a typed decision out, and nothing else happens. The gate asks a versioned
question set about a derived state, applies the tenant's declared thresholds, and returns a decision
with a reason code, the checks that withheld it, the model and question-set versions it was made
under, and an identifier derived from the state's fingerprint. Two invariants hold on every path: no
failure can produce an action, and the action always comes from the tenant policy - the judgement can
only withhold it. Shadow mode cannot act, and that is a property of the type rather than a convention
in the caller.

## Inputs and outputs

- `questions::QuestionSet::from_json(&Json) -> Result<QuestionSet, QuestionError>` loads the questions
  and their version. The gate cannot run without the four questions in `REQUIRED_QUESTIONS`
  (`fault_class`, `severity`, `restart_would_help`, `restart_discards_state`).
- `Policy::from_json(&Json) -> Result<Policy, PolicyError>` reads the tenant document: whether the
  gate is enabled, the pinned model, the state mode, the question-set version, the threshold blocks
  per action, the allowed severities and the low-confidence behaviour.
- `Gate::new(&QuestionSet, &dyn JudgeClient)` and
  `Gate::evaluate(&Json, &Policy, shadow: bool) -> Result<Decision, Error>`.
- `Decision::action() -> &str` is `"none"` unless every check passed. The rest of the record:
  `severity`, `fault_class`, `severity_confidence`, `thresholds_applied`, `failed_checks`,
  `model_version`, `questions_version`, `state_mode`, `evaluated`, `escalated`,
  `decision_unavailable`, `would_be_action`, `would_be_code`, `reason_code`, `reason_summary`,
  `reason_detail_ref`, `decision_id`, `state_fingerprint` and `usage`. `record()` is the full JSON for
  a ledger; `envelope()` is the same record without the full-text field.
- `authorize_remediation(&Policy, &RemediationRequest) -> Authorization` answers whether the hourly
  budget and the cooldown permit an attempt, taking the hysteresis answer as an argument.
- `content_address(&str) -> String` is the `artifact://sha256/<digest>` form a truncated summary is
  addressed by, and `decision_id(...)` derives the identifier.

## Refusal codes

`ReasonCode` is the closed vocabulary a decision is counted by. Two of these say the action may
proceed; the rest withhold it.

| code | means |
|---|---|
| `thresholds_satisfied` | Every threshold and policy check passed. |
| `gate_disabled` | The tenant's gate is switched off and this was not a shadow run. |
| `remediation_not_enabled_by_policy` | The tenant does not permit automatic remediation, or named no action. |
| `no_thresholds_declared` | The action has no thresholds declared. |
| `state_mode_not_declared` | The tenant declared no state mode. |
| `threshold_failed` | At least one threshold failed. |
| `severity_not_permitted` | The severity is outside the tenant's allowance. |
| `threshold_failed_and_severity_not_permitted` | Both of the above. |
| `shadow_mode` | Evaluated in shadow: recorded, and structurally incapable of acting. |
| `gate_timeout` | The service gave up waiting. |
| `gate_connection_error` | The service could not be reached. |
| `gate_rate_limited` | The service refused for rate. |
| `gate_authentication_error` | The service refused the credentials. |
| `gate_bad_request` | The request was malformed. |
| `gate_error` | The service failed in a way it did not classify. |
| `missing_answer` | An answer the gate needs was not in the response. |
| `questions_version_mismatch` | The policy pinned a question-set version the loaded set is not. |
| `model_version_mismatch` | The service answered with a model other than the pinned one, or with an alias. |
| `state_error` | The state could not be derived, or the mode is not one the boundary knows. |

`Error` is a configuration refusal the caller must fix, not a decision: a model that is not pinned to
a version, or a threshold that is not a probability. `PolicyError` and `QuestionError` are the same
kind of refusal at load time and carry prose detail rather than a code.

## Seams the caller supplies

- `JudgeClient` - `judge(&JudgeRequest) -> Result<JudgeResponse, JudgeError>`. The crate opens no
  socket and knows no address; a deployment supplies the client and the tests supply a stub.
- The question set and the policy - documents, so wording changes without a code change and the
  versions recorded on a decision refer to something a reader can fetch.
- The shadow flag - a caller decides whether a run may act at all.
- The hysteresis answer - passed into `authorize_remediation` so that function stays pure.

No clock is recorded on a decision, and no latency: a field that differs between two runs of the same
decision makes a receipt harder to compare, so the caller measures its own.

## Example

```rust
use std::collections::BTreeMap;

use judgement_gate::questions::QuestionSet;
use judgement_gate::{
    Answer, Gate, JudgeClient, JudgeError, JudgeRequest, JudgeResponse, Policy, ReasonCode, Usage,
};
use serde_json::{Value as Json, json};

const MODEL: &str = "gate-model-1.0.0";

/// The judgement service, stubbed: this crate never opens a socket.
struct Stub;

impl JudgeClient for Stub {
    fn judge(&self, _: &JudgeRequest) -> Result<JudgeResponse, JudgeError> {
        let choice = |chosen: &str| Answer::Choice {
            choice: chosen.to_owned(),
            confidence: Some(0.95),
            probabilities: BTreeMap::new(),
        };
        let mut answers = BTreeMap::new();
        answers.insert("fault_class".to_owned(), choice("unclassified"));
        answers.insert("severity".to_owned(), choice("critical"));
        answers.insert("restart_would_help".to_owned(), Answer::Noul { noul: Some(0.9) });
        answers.insert("restart_discards_state".to_owned(), Answer::Noul { noul: Some(0.05) });
        Ok(JudgeResponse {
            answers,
            model: Some(MODEL.to_owned()),
            usage: Usage::default(),
        })
    }
}

let questions = QuestionSet::from_json(&json!({
    "version": "v1",
    "model": MODEL,
    "questions": {
        "fault_class": {"type": "choice", "instructions": "What kind of fault is this?",
            "criteria": {"unclassified": "fits no category"}, "no_match_option": "unclassified"},
        "severity": {"type": "choice", "instructions": "How bad is this?",
            "criteria": {"critical": "customers cannot use the service", "warning": "internal only"},
            "no_match_option": "warning"},
        "restart_would_help": {"type": "noul", "instructions": "Would a fresh start resolve this?"},
        "restart_discards_state": {"type": "noul", "instructions": "Would a restart lose work?"}
    }
}))
.expect("a question set");

let policy = Policy::from_json(&json!({
    "tenant_id": "tenant-a",
    "auto_remediation": {"enabled": true, "target_action": "restart_container",
        "max_restarts_per_hour": 3},
    "decision_gate": {
        "enabled": true, "model": MODEL, "state_mode": "sanitized_content",
        "questions_version": "v1",
        "thresholds": {"restart_container": {
            "min_severity_confidence": 0.90, "min_restart_would_help": 0.85,
            "max_restart_discards_state": 0.15
        }},
        "on_low_confidence": "escalate"
    }
}))
.expect("a policy");

let envelope: Json = json!({
    "tenant_id": "tenant-a",
    "severity": "critical",
    "is_error": true,
    "tenant": {"id": "tenant-a", "environment": "production"},
    "event_meta": {"is_error": true, "severity": "critical", "status_code": 500,
        "stream": "stderr", "raw_message": "connection refused",
        "timestamp": "2026-01-02T03:04:05Z"},
    "host_meta": {"container": "workload-a", "hostname": "host-a"}
});

let decision = Gate::new(&questions, &Stub)
    .evaluate(&envelope, &policy, false)
    .expect("a decision");
assert_eq!(decision.action(), "restart_container");
assert_eq!(decision.reason_code, Some(ReasonCode::ThresholdsSatisfied));

// In shadow the same judgement is recorded and nothing is proposed.
let shadow = Gate::new(&questions, &Stub)
    .evaluate(&envelope, &policy, true)
    .expect("a decision");
assert_eq!(shadow.action(), "none");
assert_eq!(shadow.would_be_action.as_deref(), Some("restart_container"));
```
