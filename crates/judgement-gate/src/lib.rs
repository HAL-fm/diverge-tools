//! `judgement-gate` — typed judgement in, a typed decision out, and nothing else happens.
//!
//! The gate asks a versioned question set about a payload-boundary state, applies the tenant's declared
//! thresholds, and returns a [`Decision`]. It performs **no side effects**: no dispatch, no restart, no
//! ledger write, no notification. The caller decides what to do with the answer.
//!
//! Two invariants, both tested:
//!
//! * **Fail closed.** No failure path can produce an action. Every error class — a service timeout, a
//!   malformed answer, an undeclared state mode, a state that cannot be derived — returns
//!   `action = none` with [`Decision::decision_unavailable`] set where the judgement itself is missing.
//! * **Policy wins.** The action always comes from the tenant policy. The model's judgement can only
//!   *withhold* it, never grant it: thresholds are checked one way, and the only line that sets an
//!   action is the one after every check has passed.
//!
//! # Shadow mode cannot act, and that is structural
//!
//! [`Decision::action`] is a private field. [`Gate::evaluate`] is the only constructor path, and when
//! `shadow` is set it moves whatever the gate concluded into [`Decision::would_be_action`] and leaves the
//! action empty. A caller holding a shadow decision has no way to ask it for an action and get one, so
//! "shadow never acts" is a property of the type rather than a convention in the caller.
//!
//! # What is pinned, and what is content-addressed
//!
//! Every decision records the model version, the question-set version and the state mode it was made
//! under, plus the state's fingerprint and a decision id derived from fingerprint, thresholds, model,
//! question version and an optional window. The explanation is **structured** — a reason code, the
//! failing checks with actual and threshold values, and a bounded summary — and when the summary has to
//! be truncated the full text is content-addressed: `artifact://sha256/<digest>`, computed through
//! `canonical-json`. The full text is persisted on the record ([`Decision::record`]) and never on the
//! wire ([`Decision::envelope`]).
//!
//! # Deviations from the reference implementation
//!
//! * **The failure taxonomy is typed.** The reference classified failures by whether an exception's class
//!   name contained a word. A [`JudgeError`] variant is the same information without string matching.
//! * **Policy and question sets are typed and strictly parsed.** `enabled: "false"` is refused rather than
//!   read as true, and an unknown threshold *name* is refused rather than loading cleanly and applying
//!   nothing — the direction that turns a withheld action into a taken one.
//! * **No timing on the decision.** The reference recorded `latency_ms`. A clock is not a judgement, and a
//!   field that differs between two runs of the same decision makes a receipt harder to compare. The
//!   caller measures its own latency.
//! * **`authorize_remediation` takes the hysteresis answer as an argument.** The reference consulted a
//!   cache object for it; this crate takes a boolean so the function stays pure.
//!
//! # Example
//!
//! ```
//! use std::collections::BTreeMap;
//!
//! use judgement_gate::questions::QuestionSet;
//! use judgement_gate::{
//!     Answer, Gate, JudgeClient, JudgeError, JudgeRequest, JudgeResponse, Policy, ReasonCode, Usage,
//! };
//! use serde_json::{Value as Json, json};
//!
//! const MODEL: &str = "gate-model-1.0.0";
//!
//! /// The judgement service, stubbed: this crate never opens a socket.
//! struct Stub;
//!
//! impl JudgeClient for Stub {
//!     fn judge(&self, _: &JudgeRequest) -> Result<JudgeResponse, JudgeError> {
//!         let choice = |chosen: &str| Answer::Choice {
//!             choice: chosen.to_owned(),
//!             confidence: Some(0.95),
//!             probabilities: BTreeMap::new(),
//!         };
//!         let mut answers = BTreeMap::new();
//!         answers.insert("fault_class".to_owned(), choice("unclassified"));
//!         answers.insert("severity".to_owned(), choice("critical"));
//!         answers.insert("restart_would_help".to_owned(), Answer::Noul { noul: Some(0.9) });
//!         answers.insert("restart_discards_state".to_owned(), Answer::Noul { noul: Some(0.05) });
//!         Ok(JudgeResponse {
//!             answers,
//!             model: Some(MODEL.to_owned()),
//!             usage: Usage::default(),
//!         })
//!     }
//! }
//!
//! let questions = QuestionSet::from_json(&json!({
//!     "version": "v1",
//!     "model": MODEL,
//!     "questions": {
//!         "fault_class": {"type": "choice", "instructions": "What kind of fault is this?",
//!             "criteria": {"unclassified": "fits no category"}, "no_match_option": "unclassified"},
//!         "severity": {"type": "choice", "instructions": "How bad is this?",
//!             "criteria": {"critical": "customers cannot use the service", "warning": "internal only"},
//!             "no_match_option": "warning"},
//!         "restart_would_help": {"type": "noul", "instructions": "Would a fresh start resolve this?"},
//!         "restart_discards_state": {"type": "noul", "instructions": "Would a restart lose work?"}
//!     }
//! }))
//! .expect("a question set");
//!
//! let policy = Policy::from_json(&json!({
//!     "tenant_id": "tenant-a",
//!     "auto_remediation": {"enabled": true, "target_action": "restart_container",
//!         "max_restarts_per_hour": 3},
//!     "decision_gate": {
//!         "enabled": true, "model": MODEL, "state_mode": "sanitized_content",
//!         "questions_version": "v1",
//!         "thresholds": {"restart_container": {
//!             "min_severity_confidence": 0.90, "min_restart_would_help": 0.85,
//!             "max_restart_discards_state": 0.15
//!         }},
//!         "on_low_confidence": "escalate"
//!     }
//! }))
//! .expect("a policy");
//!
//! let envelope: Json = json!({
//!     "tenant_id": "tenant-a",
//!     "severity": "critical",
//!     "is_error": true,
//!     "tenant": {"id": "tenant-a", "environment": "production"},
//!     "event_meta": {"is_error": true, "severity": "critical", "status_code": 500,
//!         "stream": "stderr", "raw_message": "connection refused",
//!         "timestamp": "2026-01-02T03:04:05Z"},
//!     "host_meta": {"container": "workload-a", "hostname": "host-a"}
//! });
//!
//! let decision = Gate::new(&questions, &Stub)
//!     .evaluate(&envelope, &policy, false)
//!     .expect("a decision");
//! assert_eq!(decision.action(), "restart_container");
//! assert_eq!(decision.reason_code, Some(ReasonCode::ThresholdsSatisfied));
//!
//! // In shadow the same judgement is recorded and nothing is proposed.
//! let shadow = Gate::new(&questions, &Stub)
//!     .evaluate(&envelope, &policy, true)
//!     .expect("a decision");
//! assert_eq!(shadow.action(), "none");
//! assert_eq!(shadow.would_be_action.as_deref(), Some("restart_container"));
//! ```
//! use std::collections::BTreeMap;
//!
//! use judgement_gate::questions::QuestionSet;
//! use judgement_gate::{
//!     Answer, Gate, JudgeClient, JudgeError, JudgeRequest, JudgeResponse, Policy, ReasonCode, Usage,
//! };
//! use serde_json::{Value as Json, json};
//!
//! const MODEL: &str = "gate-model-1.0.0";
//!
//! /// The judgement service, stubbed: this crate never opens a socket.
//! struct Stub;
//!
//! impl JudgeClient for Stub {
//!     fn judge(&self, _: &JudgeRequest) -> Result<JudgeResponse, JudgeError> {
//!         let choice = |chosen: &str| Answer::Choice {
//!             choice: chosen.to_owned(),
//!             confidence: Some(0.95),
//!             probabilities: BTreeMap::new(),
//!         };
//!         let mut answers = BTreeMap::new();
//!         answers.insert("fault_class".to_owned(), choice("unclassified"));
//!         answers.insert("severity".to_owned(), choice("critical"));
//!         answers.insert(
//!             "restart_would_help".to_owned(),
//!             Answer::Noul { noul: Some(0.9) },
//!         );
//!         answers.insert(
//!             "restart_discards_state".to_owned(),
//!             Answer::Noul { noul: Some(0.05) },
//!         );
//!         Ok(JudgeResponse {
//!             answers,
//!             model: Some(MODEL.to_owned()),
//!             usage: Usage::default(),
//!         })
//!     }
//! }
//!
//! let questions = QuestionSet::from_json(&json!({
//!     "version": "v1",
//!     "model": MODEL,
//!     "questions": {
//!         "fault_class": {
//!             "type": "choice",
//!             "instructions": "What kind of fault does this describe?",
//!             "criteria": {"unclassified": "fits none of the categories"},
//!             "no_match_option": "unclassified"
//!         },
//!         "severity": {
//!             "type": "choice",
//!             "instructions": "How bad is this for the customers?",
//!             "criteria": {
//!                 "critical": "customers cannot use the service",
//!                 "warning": "internal only"
//!             },
//!             "no_match_option": "warning"
//!         },
//!         "restart_would_help": {
//!             "type": "noul",
//!             "instructions": "Would a fresh process start resolve this?"
//!         },
//!         "restart_discards_state": {
//!             "type": "noul",
//!             "instructions": "Would starting again risk unsaved work?"
//!         }
//!     }
//! }))
//! .expect("a question set");
//!
//! let policy = Policy::from_json(&json!({
//!     "tenant_id": "tenant-a",
//!     "auto_remediation": {
//!         "enabled": true,
//!         "target_action": "restart_container",
//!         "max_restarts_per_hour": 3
//!     },
//!     "decision_gate": {
//!         "enabled": true,
//!         "model": MODEL,
//!         "state_mode": "sanitized_content",
//!         "questions_version": "v1",
//!         "thresholds": {
//!             "restart_container": {
//!                 "min_severity_confidence": 0.90,
//!                 "min_restart_would_help": 0.85,
//!                 "max_restart_discards_state": 0.15
//!             }
//!         },
//!         "on_low_confidence": "escalate"
//!     }
//! }))
//! .expect("a policy");
//!
//! let envelope: Json = json!({
//!     "tenant_id": "tenant-a",
//!     "severity": "critical",
//!     "is_error": true,
//!     "tenant": {"id": "tenant-a", "environment": "production"},
//!     "event_meta": {
//!         "is_error": true,
//!         "severity": "critical",
//!         "status_code": 500,
//!         "stream": "stderr",
//!         "raw_message": "connection refused",
//!         "timestamp": "2026-01-02T03:04:05Z"
//!     },
//!     "host_meta": {"container": "workload-a", "hostname": "host-a"}
//! });
//!
//! let decision = Gate::new(&questions, &Stub)
//!     .evaluate(&envelope, &policy, false)
//!     .expect("a decision");
//! assert_eq!(decision.action(), "restart_container");
//! assert_eq!(decision.reason_code, Some(ReasonCode::ThresholdsSatisfied));
//!
//! // In shadow the same judgement is recorded and nothing is proposed.
//! let shadow = Gate::new(&questions, &Stub)
//!     .evaluate(&envelope, &policy, true)
//!     .expect("a decision");
//! assert_eq!(shadow.action(), "none");
//! assert_eq!(
//!     shadow.would_be_action.as_deref(),
//!     Some("restart_container")
//! );
//! ```

use std::collections::BTreeMap;

use payload_boundary::{Mode, derive_state, state_fingerprint};
use serde_json::{Map, Value as Json, json};

pub mod client;
pub mod policy;
pub mod questions;

pub use client::{Answer, JudgeClient, JudgeError, JudgeRequest, JudgeResponse, Usage};
pub use policy::{GatePolicy, OnLowConfidence, Policy, PolicyError, Thresholds};
pub use questions::{Kind, Question, QuestionError, QuestionSet};

/// The longest summary a decision carries. Anything longer is content-addressed.
pub const MAX_REASON_SUMMARY: usize = 200;

/// The question-set version assumed when a policy names none.
pub const DEFAULT_QUESTIONS_VERSION: &str = "v1";

/// The severities a judgement must carry to be actionable, unless the tenant narrows them.
pub const DEFAULT_ALLOWED_SEVERITIES: [&str; 1] = ["critical"];

/// The questions the gate cannot judge without.
///
/// Named here rather than in the question document: a question set that omits one of these cannot answer
/// the gate's question, and the gate says so instead of sending a call it cannot use.
pub const REQUIRED_QUESTIONS: [&str; 4] = [
    "fault_class",
    "severity",
    "restart_would_help",
    "restart_discards_state",
];

/// Why a decision says what it says.
///
/// A closed set, so a reason can be counted, filtered and alerted on without parsing prose. The reference
/// raised on an unknown code; an enum makes the same mistake a compile error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReasonCode {
    /// The tenant's gate is switched off and this was not a shadow run.
    GateDisabled,
    /// The tenant does not permit automatic remediation, or named no action.
    RemediationNotEnabledByPolicy,
    /// The action has no thresholds declared.
    NoThresholdsDeclared,
    /// The tenant declared no state mode.
    StateModeNotDeclared,
    /// Every threshold and policy check passed.
    ThresholdsSatisfied,
    /// At least one threshold failed.
    ThresholdFailed,
    /// The severity is outside the tenant's allowance.
    SeverityNotPermitted,
    /// Both of the above.
    ThresholdFailedAndSeverityNotPermitted,
    /// Evaluated in shadow: recorded, and structurally incapable of acting.
    ShadowMode,
    /// The service gave up waiting.
    GateTimeout,
    /// The service could not be reached.
    GateConnectionError,
    /// The service refused for rate.
    GateRateLimited,
    /// The service refused the credentials.
    GateAuthenticationError,
    /// The request was malformed.
    GateBadRequest,
    /// The service failed in a way it did not classify.
    GateError,
    /// An answer the gate needs was not in the response.
    MissingAnswer,
    /// The policy pinned a question-set version the loaded set is not.
    QuestionsVersionMismatch,
    /// The service answered with a model other than the pinned one, or with an alias.
    ModelVersionMismatch,
    /// The state could not be derived, or the mode is not one the boundary knows.
    StateError,
}

impl ReasonCode {
    /// Every code, in the reference's order.
    pub const ALL: [Self; 19] = [
        Self::GateDisabled,
        Self::RemediationNotEnabledByPolicy,
        Self::NoThresholdsDeclared,
        Self::StateModeNotDeclared,
        Self::ThresholdsSatisfied,
        Self::ThresholdFailed,
        Self::SeverityNotPermitted,
        Self::ThresholdFailedAndSeverityNotPermitted,
        Self::ShadowMode,
        Self::GateTimeout,
        Self::GateConnectionError,
        Self::GateRateLimited,
        Self::GateAuthenticationError,
        Self::GateBadRequest,
        Self::GateError,
        Self::MissingAnswer,
        Self::QuestionsVersionMismatch,
        Self::ModelVersionMismatch,
        Self::StateError,
    ];

    /// The wire form.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GateDisabled => "gate_disabled",
            Self::RemediationNotEnabledByPolicy => "remediation_not_enabled_by_policy",
            Self::NoThresholdsDeclared => "no_thresholds_declared",
            Self::StateModeNotDeclared => "state_mode_not_declared",
            Self::ThresholdsSatisfied => "thresholds_satisfied",
            Self::ThresholdFailed => "threshold_failed",
            Self::SeverityNotPermitted => "severity_not_permitted",
            Self::ThresholdFailedAndSeverityNotPermitted => {
                "threshold_failed_and_severity_not_permitted"
            }
            Self::ShadowMode => "shadow_mode",
            Self::GateTimeout => "gate_timeout",
            Self::GateConnectionError => "gate_connection_error",
            Self::GateRateLimited => "gate_rate_limited",
            Self::GateAuthenticationError => "gate_authentication_error",
            Self::GateBadRequest => "gate_bad_request",
            Self::GateError => "gate_error",
            Self::MissingAnswer => "missing_answer",
            Self::QuestionsVersionMismatch => "questions_version_mismatch",
            Self::ModelVersionMismatch => "model_version_mismatch",
            Self::StateError => "state_error",
        }
    }
}

impl std::fmt::Display for ReasonCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One threshold that withheld the action.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// Which check.
    pub check: String,
    /// What the judgement actually said.
    pub actual: Json,
    /// What the policy required.
    pub threshold: Json,
    /// The comparison that failed: `lt`, `gt` or `not_in`.
    pub comparison: &'static str,
}

impl Check {
    /// The check as the ledger records it.
    #[must_use]
    pub fn to_json(&self) -> Json {
        json!({
            "check": self.check,
            "actual": self.actual,
            "threshold": self.threshold,
            "comparison": self.comparison,
        })
    }

    /// The check as one line of prose, for the summary.
    fn prose(&self) -> String {
        format!(
            "{} {} {} {}",
            self.check,
            render(&self.actual),
            self.comparison,
            render(&self.threshold)
        )
    }
}

fn render(value: &Json) -> String {
    match value {
        Json::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// A proposal. [`Decision::action`] is `"none"` unless every check passed and the run had authority.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    action: Option<String>,
    /// The severity the gate judged.
    pub severity: Option<String>,
    /// The severity the detector reported, kept beside the judgement so a divergence stays visible.
    pub reported_severity: Option<String>,
    /// The fault class the gate judged.
    pub fault_class: Option<String>,
    /// The confidence the severity judgement carried.
    pub severity_confidence: Option<f64>,
    /// The confidence the fault-class judgement carried.
    pub class_confidence: Option<f64>,
    /// Every answer, as the service returned it.
    pub raw_answers: BTreeMap<String, Json>,
    /// The thresholds that were applied.
    pub thresholds_applied: BTreeMap<String, f64>,
    /// The checks that withheld the action.
    pub failed_checks: Vec<Check>,
    /// The model version, pinned and recorded.
    pub model_version: Option<String>,
    /// The question-set version, pinned and recorded.
    pub questions_version: Option<String>,
    /// The state mode the judgement was made under.
    pub state_mode: Option<String>,
    /// Which tenant policy was applied.
    pub policy_source: Option<String>,
    /// Whether a judgement was actually made.
    pub evaluated: bool,
    /// Whether a human should look.
    pub escalated: bool,
    /// Whether the judgement could not be obtained.
    pub decision_unavailable: bool,
    /// What the gate would have done, in shadow.
    pub would_be_action: Option<String>,
    /// What the gate would have said, in shadow.
    pub would_be_code: Option<ReasonCode>,
    /// Why this decision says what it says.
    pub reason_code: Option<ReasonCode>,
    /// A bounded, human-readable summary.
    pub reason_summary: String,
    /// A content address for the full summary, when the bounded one had to be truncated.
    pub reason_detail_ref: Option<String>,
    reason_detail_full: Option<String>,
    /// Stable for identical state, thresholds, model and window.
    pub decision_id: Option<String>,
    /// The state's fingerprint.
    pub state_fingerprint: Option<String>,
    /// Token usage, where the service reported it.
    pub usage: Usage,
    /// The service's request id, when a failure carried one. Never invented.
    pub request_id: Option<String>,
}

impl Decision {
    fn new(policy_source: Option<&str>) -> Self {
        Self {
            action: None,
            severity: None,
            reported_severity: None,
            fault_class: None,
            severity_confidence: None,
            class_confidence: None,
            raw_answers: BTreeMap::new(),
            thresholds_applied: BTreeMap::new(),
            failed_checks: Vec::new(),
            model_version: None,
            questions_version: None,
            state_mode: None,
            policy_source: policy_source.map(str::to_owned),
            evaluated: false,
            escalated: false,
            decision_unavailable: false,
            would_be_action: None,
            would_be_code: None,
            reason_code: None,
            reason_summary: String::new(),
            reason_detail_ref: None,
            reason_detail_full: None,
            decision_id: None,
            state_fingerprint: None,
            usage: Usage::default(),
            request_id: None,
        }
    }

    /// The action this decision proposes: `"none"` unless every check passed.
    ///
    /// A shadow decision returns `"none"` here by construction, and what it would have done is on
    /// [`Decision::would_be_action`].
    #[must_use]
    pub fn action(&self) -> &str {
        self.action.as_deref().unwrap_or("none")
    }

    /// The full record, for an append-only ledger.
    #[must_use]
    pub fn record(&self) -> Json {
        self.to_json(true)
    }

    /// What goes on the wire: the same record without the unbounded prose.
    #[must_use]
    pub fn envelope(&self) -> Json {
        self.to_json(false)
    }

    /// The full summary, when it was too long for the wire.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        self.reason_detail_full.as_deref()
    }

    fn to_json(&self, include_detail: bool) -> Json {
        let mut map = Map::new();
        map.insert("action".to_owned(), json!(self.action()));
        map.insert("severity".to_owned(), json!(self.severity));
        map.insert(
            "reported_severity".to_owned(),
            json!(self.reported_severity),
        );
        map.insert("fault_class".to_owned(), json!(self.fault_class));
        map.insert(
            "severity_confidence".to_owned(),
            json!(self.severity_confidence),
        );
        map.insert("class_confidence".to_owned(), json!(self.class_confidence));
        map.insert("raw_answers".to_owned(), json!(self.raw_answers));
        map.insert(
            "thresholds_applied".to_owned(),
            json!(self.thresholds_applied),
        );
        map.insert(
            "failed_checks".to_owned(),
            Json::Array(self.failed_checks.iter().map(Check::to_json).collect()),
        );
        map.insert("model_version".to_owned(), json!(self.model_version));
        map.insert(
            "questions_version".to_owned(),
            json!(self.questions_version),
        );
        map.insert("state_mode".to_owned(), json!(self.state_mode));
        map.insert("policy_source".to_owned(), json!(self.policy_source));
        map.insert("evaluated".to_owned(), json!(self.evaluated));
        map.insert("escalated".to_owned(), json!(self.escalated));
        map.insert(
            "decision_unavailable".to_owned(),
            json!(self.decision_unavailable),
        );
        map.insert("would_be_action".to_owned(), json!(self.would_be_action));
        map.insert(
            "would_be_code".to_owned(),
            json!(self.would_be_code.map(ReasonCode::as_str)),
        );
        map.insert(
            "reason_code".to_owned(),
            json!(self.reason_code.map(ReasonCode::as_str)),
        );
        map.insert("reason_summary".to_owned(), json!(self.reason_summary));
        map.insert(
            "reason_detail_ref".to_owned(),
            json!(self.reason_detail_ref),
        );
        if include_detail {
            map.insert(
                "reason_detail_full".to_owned(),
                json!(self.reason_detail_full),
            );
        }
        map.insert("decision_id".to_owned(), json!(self.decision_id));
        map.insert(
            "state_fingerprint".to_owned(),
            json!(self.state_fingerprint),
        );
        map.insert("usage".to_owned(), self.usage.to_json());
        map.insert("request_id".to_owned(), json!(self.request_id));
        Json::Object(map)
    }
}

/// A configuration error the caller must fix — never a decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    /// What is wrong.
    pub detail: String,
}

impl Error {
    fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "configuration: {}", self.detail)
    }
}

impl std::error::Error for Error {}

/// The gate: one instruction, judged against one policy.
///
/// Construct it per run with the question set and the client; it holds no state and never mutates one.
pub struct Gate<'a> {
    questions: &'a QuestionSet,
    client: &'a dyn JudgeClient,
}

impl<'a> Gate<'a> {
    /// Wire the gate to a question set and a client.
    #[must_use]
    pub fn new(questions: &'a QuestionSet, client: &'a dyn JudgeClient) -> Self {
        Self { questions, client }
    }

    /// Judge one event and return a decision.
    ///
    /// `shadow` evaluates even when the tenant's gate is switched off, records what the gate would have
    /// done, and returns an action of `"none"` unconditionally — that is what makes a shadow run safe on
    /// live traffic.
    ///
    /// # Errors
    /// [`Error`] only for a configuration the caller must fix: a model that is not pinned to a version, or
    /// a question set that cannot answer the gate's question. Every other outcome is a decision.
    pub fn evaluate(
        &self,
        envelope: &Json,
        policy: &Policy,
        shadow: bool,
    ) -> Result<Decision, Error> {
        let mut decision = Decision::new(policy.tenant_id.as_deref());
        let gate = &policy.gate;

        if !gate.enabled && !shadow {
            decline(&mut decision, ReasonCode::GateDisabled, false, None, "");
            return Ok(apply_shadow(decision, shadow));
        }

        let remediation = policy.remediation();
        let thresholds =
            remediation.map_or_else(Thresholds::default, |action| policy.thresholds_for(action));

        // A threshold that is not a probability is a policy the caller must fix, not a judgement to
        // withhold: refusing here is the same class of failure as an unpinned model.
        if let Some(name) = thresholds.invalid() {
            return Err(Error::new(format!(
                "threshold '{name}' for action '{}' is not a probability in [0, 1]",
                policy.target_action
            )));
        }

        let config_block = if remediation.is_none() {
            Some(ReasonCode::RemediationNotEnabledByPolicy)
        } else if thresholds.is_empty() {
            Some(ReasonCode::NoThresholdsDeclared)
        } else {
            None
        };

        if let Some(code) = config_block
            && !shadow
        {
            decline(
                &mut decision,
                code,
                false,
                None,
                &format!("{code} (target_action={})", policy.target_action),
            );
            return Ok(apply_shadow(decision, shadow));
        }
        // In shadow, a configuration block is not a reason to skip the judgement: the point of a shadow
        // period is evidence about the gate's answers, and a tenant that never remediates is exactly the
        // one whose thresholds cannot yet be justified from data. Evaluate, record, permit nothing.

        let mode = match gate.state_mode.as_deref() {
            Some(text) => match Mode::parse(text) {
                Some(mode) => mode,
                None => {
                    decline(
                        &mut decision,
                        ReasonCode::StateError,
                        true,
                        None,
                        &format!("unknown state mode '{text}'"),
                    );
                    return Ok(apply_shadow(decision, shadow));
                }
            },
            None => {
                decline(
                    &mut decision,
                    ReasonCode::StateModeNotDeclared,
                    false,
                    None,
                    "",
                );
                return Ok(apply_shadow(decision, shadow));
            }
        };

        let model = pin_model(gate.model.as_deref())?;

        // A policy that pinned a version is asking for *that* set. Answering with another one is a
        // judgement about different questions, whatever the scores say.
        if let Some(declared) = gate.questions_version.as_deref()
            && declared != self.questions.version
        {
            decline(
                &mut decision,
                ReasonCode::QuestionsVersionMismatch,
                true,
                None,
                &format!(
                    "questions_version_mismatch: policy pinned '{declared}', loaded set is '{}'",
                    self.questions.version
                ),
            );
            return Ok(apply_shadow(decision, shadow));
        }

        let missing = self.questions.misses(&REQUIRED_QUESTIONS);
        if !missing.is_empty() {
            decline(
                &mut decision,
                ReasonCode::MissingAnswer,
                true,
                None,
                &format!("missing_answer:{}", missing.join(",")),
            );
            return Ok(apply_shadow(decision, shadow));
        }

        let state = match derive_state(envelope, mode) {
            Ok(state) => state,
            Err(error) => {
                decline(
                    &mut decision,
                    ReasonCode::StateError,
                    true,
                    None,
                    &truncate(&error.to_string(), MAX_REASON_SUMMARY),
                );
                return Ok(apply_shadow(decision, shadow));
            }
        };

        decision.state_mode = Some(mode.as_str().to_owned());
        decision.thresholds_applied = thresholds.to_json();
        decision.questions_version = Some(self.questions.version.clone());
        decision.reported_severity = state.reported_severity.clone();

        let fingerprint = match state_fingerprint(&state) {
            Ok(fingerprint) => fingerprint,
            Err(error) => {
                decline(
                    &mut decision,
                    ReasonCode::StateError,
                    true,
                    None,
                    &truncate(&error.to_string(), MAX_REASON_SUMMARY),
                );
                return Ok(apply_shadow(decision, shadow));
            }
        };
        decision.decision_id = Some(decision_id(
            &fingerprint,
            &thresholds.to_json(),
            &model,
            &self.questions.version,
            None,
        ));
        decision.state_fingerprint = Some(fingerprint);

        let request = JudgeRequest {
            state: state.to_json(),
            questions: self.questions.to_request_json(),
            model: model.clone(),
        };

        // ---- the call ---------------------------------------------------
        let response = match self.client.judge(&request) {
            Ok(response) => response,
            Err(error) => {
                let code = match &error {
                    JudgeError::Timeout => ReasonCode::GateTimeout,
                    JudgeError::Connection => ReasonCode::GateConnectionError,
                    JudgeError::RateLimited => ReasonCode::GateRateLimited,
                    JudgeError::Authentication => ReasonCode::GateAuthenticationError,
                    JudgeError::BadRequest => ReasonCode::GateBadRequest,
                    JudgeError::Service { .. } | JudgeError::Other { .. } => ReasonCode::GateError,
                };
                decline(
                    &mut decision,
                    code,
                    true,
                    None,
                    &truncate(&error.detail(), 120),
                );
                decision.request_id = error.request_id().map(str::to_owned);
                return Ok(apply_shadow(decision, shadow));
            }
        };

        // ---- read the answers -------------------------------------------
        // The service says which model answered. If it says something other than what was pinned — or
        // names an alias — the thresholds being applied were calibrated against a different model, and
        // the judgement is refused rather than recorded.
        if let Some(reported) = response.model.as_deref()
            && (reported != model || reported.ends_with("-latest"))
        {
            decline(
                &mut decision,
                ReasonCode::ModelVersionMismatch,
                true,
                None,
                &format!("model_version_mismatch: pinned '{model}', answered '{reported}'"),
            );
            return Ok(apply_shadow(decision, shadow));
        }
        decision.model_version = Some(model.clone());
        decision.usage = response.usage.clone();
        for (id, answer) in &response.answers {
            decision.raw_answers.insert(id.clone(), answer.to_json());
        }

        let missing: Vec<&str> = REQUIRED_QUESTIONS
            .into_iter()
            .filter(|id| !response.answers.contains_key(*id))
            .collect();
        if !missing.is_empty() {
            decline(
                &mut decision,
                ReasonCode::MissingAnswer,
                true,
                None,
                &format!("missing_answer:{}", missing.join(",")),
            );
            return Ok(apply_shadow(decision, shadow));
        }

        let answer = |id: &str| response.answers.get(id);
        decision.fault_class = answer("fault_class")
            .and_then(Answer::choice)
            .map(str::to_owned);
        decision.class_confidence = answer("fault_class").and_then(Answer::confidence);
        decision.severity = answer("severity")
            .and_then(Answer::choice)
            .map(str::to_owned);
        decision.severity_confidence = answer("severity").and_then(Answer::confidence);
        let help = answer("restart_would_help").and_then(Answer::noul);
        let discards = answer("restart_discards_state").and_then(Answer::noul);

        // ---- shadow with a configuration block: record, permit nothing ---
        if let Some(code) = config_block {
            decision.evaluated = true;
            decline(
                &mut decision,
                code,
                false,
                None,
                &format!(
                    "{code} (target_action={}); judgment recorded in shadow for evidence only",
                    policy.target_action
                ),
            );
            return Ok(apply_shadow(decision, shadow));
        }

        // ---- every threshold can only withhold --------------------------
        //
        // Each check asks the same question of its score: is it a probability? A value that is not one
        // fails the check rather than sliding past the comparison.
        let mut failed: Vec<Check> = Vec::new();
        if let Some(minimum) = thresholds.min_severity_confidence {
            match probability(decision.severity_confidence) {
                Some(got) if got >= minimum => {}
                Some(got) => failed.push(check(
                    "min_severity_confidence",
                    json!(round4(got)),
                    json!(minimum),
                    "lt",
                )),
                None => failed.push(check(
                    "min_severity_confidence",
                    actual(decision.severity_confidence),
                    json!(minimum),
                    "invalid",
                )),
            }
        }
        if let Some(minimum) = thresholds.min_restart_would_help {
            match probability(help) {
                Some(value) if value >= minimum => {}
                Some(value) => failed.push(check(
                    "min_restart_would_help",
                    json!(value),
                    json!(minimum),
                    "lt",
                )),
                None => failed.push(check(
                    "min_restart_would_help",
                    actual(help),
                    json!(minimum),
                    "invalid",
                )),
            }
        }
        if let Some(maximum) = thresholds.max_restart_discards_state {
            match probability(discards) {
                Some(value) if value <= maximum => {}
                Some(value) => failed.push(check(
                    "max_restart_discards_state",
                    json!(value),
                    json!(maximum),
                    "gt",
                )),
                None => failed.push(check(
                    "max_restart_discards_state",
                    actual(discards),
                    json!(maximum),
                    "invalid",
                )),
            }
        }
        if let Some(minimum) = thresholds.min_is_transient {
            // A declared threshold whose question went unanswered withholds: silence is not a pass.
            match probability(answer("is_transient").and_then(Answer::noul)) {
                Some(value) if value >= minimum => {}
                Some(value) => failed.push(check(
                    "min_is_transient",
                    json!(value),
                    json!(minimum),
                    "lt",
                )),
                None => failed.push(check(
                    "min_is_transient",
                    actual(answer("is_transient").and_then(Answer::noul)),
                    json!(minimum),
                    "invalid",
                )),
            }
        }

        let permitted: Vec<String> = gate.allowed_severities.clone().unwrap_or_else(|| {
            DEFAULT_ALLOWED_SEVERITIES
                .iter()
                .map(|severity| (*severity).to_owned())
                .collect()
        });
        let severity_blocked = decision
            .severity
            .as_deref()
            .is_none_or(|severity| !permitted.iter().any(|allowed| allowed == severity));
        if severity_blocked {
            failed.push(check(
                "allowed_severities",
                json!(decision.severity),
                json!(permitted),
                "not_in",
            ));
        }

        decision.evaluated = true;

        if !failed.is_empty() {
            let code = match (severity_blocked, failed.len()) {
                (true, 1) => ReasonCode::SeverityNotPermitted,
                (true, _) => ReasonCode::ThresholdFailedAndSeverityNotPermitted,
                (false, _) => ReasonCode::ThresholdFailed,
            };
            let checks = failed.clone();
            decline(&mut decision, code, false, Some(checks), "");
            decision.escalated = gate.on_low_confidence == OnLowConfidence::Escalate;
            if gate.on_low_confidence == OnLowConfidence::RouteOnly {
                decision.reason_summary = truncate(
                    &format!("route_only: {}", decision.reason_summary),
                    MAX_REASON_SUMMARY,
                );
            }
            return Ok(apply_shadow(decision, shadow));
        }

        if let Some(action) = remediation {
            decision.action = Some(action.to_owned());
        }
        explain(
            &mut decision,
            ReasonCode::ThresholdsSatisfied,
            Vec::new(),
            &format!("thresholds_satisfied for {}", policy.target_action),
        );
        Ok(apply_shadow(decision, shadow))
    }
}

fn pin_model(model: Option<&str>) -> Result<String, Error> {
    match model {
        Some(model) if !model.trim().is_empty() && !model.ends_with("-latest") => {
            Ok(model.trim().to_owned())
        }
        _ => Err(Error::new(
            "the gate model must pin a version (for example 'gate-model-1.13.0'); an alias invalidates calibrated thresholds",
        )),
    }
}

/// Every early exit funnels through here, so no path can produce an action.
fn decline(
    decision: &mut Decision,
    code: ReasonCode,
    unavailable: bool,
    checks: Option<Vec<Check>>,
    detail: &str,
) {
    decision.action = None;
    decision.decision_unavailable = unavailable;
    let checks = checks.unwrap_or_default();
    let escalates = matches!(
        code,
        ReasonCode::ThresholdFailed
            | ReasonCode::SeverityNotPermitted
            | ReasonCode::ThresholdFailedAndSeverityNotPermitted
    ) || unavailable;
    explain(decision, code, checks, detail);
    decision.escalated = escalates;
}

/// Attach a code, the failing checks and a bounded summary.
fn explain(decision: &mut Decision, code: ReasonCode, checks: Vec<Check>, detail: &str) {
    decision.reason_code = Some(code);
    decision.failed_checks = checks.clone();
    let prose = if detail.is_empty() {
        checks
            .iter()
            .map(Check::prose)
            .collect::<Vec<String>>()
            .join("; ")
    } else {
        detail.to_owned()
    };
    let summary = if prose.is_empty() {
        code.as_str().to_owned()
    } else {
        format!("{code}: {prose}")
    };
    if summary.chars().count() > MAX_REASON_SUMMARY {
        decision.reason_detail_full = Some(summary.clone());
        decision.reason_detail_ref = Some(content_address(&summary));
        let truncated: String = summary.chars().take(MAX_REASON_SUMMARY - 3).collect();
        decision.reason_summary = format!("{truncated}...");
    } else {
        decision.reason_summary = summary;
    }
}

/// Shadow never acts: the verdict is preserved, the authority is removed.
fn apply_shadow(mut decision: Decision, shadow: bool) -> Decision {
    if !shadow {
        return decision;
    }
    let would_be_action = decision.action().to_owned();
    let would_be_code = decision.reason_code;
    let summary = decision.reason_summary.clone();
    decision.would_be_action = Some(would_be_action.clone());
    decision.would_be_code = would_be_code;
    decision.action = None;
    decision.escalated = false;
    let checks = decision.failed_checks.clone();
    explain(
        &mut decision,
        ReasonCode::ShadowMode,
        checks,
        &format!(
            "would_be={would_be_action} ({}); {summary}",
            would_be_code.map_or("none", ReasonCode::as_str)
        ),
    );
    decision
}

fn check(name: &str, actual: Json, threshold: Json, comparison: &'static str) -> Check {
    Check {
        check: name.to_owned(),
        actual,
        threshold,
        comparison,
    }
}

/// A judgement score is a probability in `[0, 1]`, and anything else is not a score.
///
/// This is the difference between a threshold that withholds and one that cannot: `NaN < minimum` is
/// false in every language that gets this wrong, and `7.0` clears any minimum you like. A value that is
/// not a probability fails the check it is compared against, whatever the comparison is.
fn probability(value: Option<f64>) -> Option<f64> {
    value.filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
}

/// The evidence, rendered honestly: a non-finite value cannot be a JSON number, so it travels as text.
fn actual(value: Option<f64>) -> Json {
    match value {
        Some(value) if value.is_finite() => json!(value),
        Some(value) => json!(value.to_string()),
        None => Json::Null,
    }
}

fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    text.chars().take(limit).collect()
}

/// A content address: the digest of what it points at, not a row number.
///
/// A decision record is evidence. Storing the full explanation under its own digest means a reader can
/// verify the reference without trusting the ledger, and the reference survives the ledger being rebuilt.
#[must_use]
pub fn content_address(text: &str) -> String {
    let digest = canonical_json::canonical_sha256(
        &canonical_json::from_json(
            &serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned()),
        )
        .unwrap_or_else(|_| canonical_json::from_json("\"\"").expect("a string is canonical")),
    )
    .unwrap_or_default();
    format!("artifact://sha256/{digest}")
}

/// The decision id: stable for identical state, thresholds, model, question version and window.
#[must_use]
pub fn decision_id(
    fingerprint: &str,
    thresholds: &BTreeMap<String, f64>,
    model: &str,
    questions_version: &str,
    window: Option<i64>,
) -> String {
    // Thresholds travel as decimals rather than as JSON numbers: a canonical document refuses a float,
    // and it refuses it for a good reason — the binary value is not the decimal the operator wrote. The
    // id is this crate's identifier, so the rendering is fixed here: the shortest round-trip decimal.
    let rendered: BTreeMap<String, String> = thresholds
        .iter()
        .map(|(name, value)| (name.clone(), format!("{value}")))
        .collect();
    let payload = json!({
        "fp": fingerprint,
        "t": rendered,
        "m": model,
        "v": questions_version,
        "w": window,
    });
    let text = serde_json::to_string(&payload).unwrap_or_default();
    let digest = canonical_json::from_json(&text)
        .ok()
        .and_then(|value| canonical_json::canonical_sha256(&value).ok())
        .unwrap_or_default();
    digest.chars().take(16).collect()
}

/// Whether a remediation may fire. Pure, and the caller checks again.
///
/// A missing cap is not unlimited. A negative count is not a remaining budget. Nothing here grants a
/// restart that the policy, the judgement and the budget do not all allow.
#[must_use]
pub fn authorize_remediation(policy: &Policy, request: &RemediationRequest<'_>) -> Authorization {
    let action = policy.remediation().unwrap_or("none");
    let permitted = policy.remediation().is_some();
    let cap = policy.max_restarts_per_hour;
    let budget_ok = cap.is_some_and(|cap| request.restarts_this_hour < cap);
    let gate_ok = request.decision.action() == action
        && request.decision.reason_code == Some(ReasonCode::ThresholdsSatisfied)
        && !request.decision.decision_unavailable
        && request.decision.would_be_action.is_none();
    let reported_ok = request.reported_severity == Some("critical");

    let reason = if !permitted {
        AuthorizationReason::PolicyWithheld
    } else if !reported_ok {
        AuthorizationReason::ReportedSeverityNotCritical
    } else if !gate_ok {
        AuthorizationReason::GateWithheld
    } else if request.hysteresis_suppressed {
        AuthorizationReason::HysteresisSuppressed
    } else if !budget_ok {
        AuthorizationReason::BudgetExhausted
    } else {
        AuthorizationReason::Authorized
    };
    let fire = reason == AuthorizationReason::Authorized;
    Authorization {
        fire,
        action: if fire {
            action.to_owned()
        } else {
            "none".to_owned()
        },
        reason,
        policy_permitted: permitted,
        budget_ok,
        gate_ok,
        reported_ok,
        restarts_this_hour: request.restarts_this_hour,
        max_restarts_per_hour: cap,
    }
}

/// What the caller knows about the moment of authorization.
#[derive(Debug, Clone)]
pub struct RemediationRequest<'a> {
    /// The decision being acted on.
    pub decision: &'a Decision,
    /// The severity the detector reported for this event.
    pub reported_severity: Option<&'a str>,
    /// Restarts already taken this hour.
    pub restarts_this_hour: u32,
    /// Whether a hysteresis rule says this fault class was acted on too recently.
    pub hysteresis_suppressed: bool,
}

/// Why a remediation was allowed or withheld.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorizationReason {
    /// Allowed.
    Authorized,
    /// The policy does not permit remediation.
    PolicyWithheld,
    /// The detector's own severity was not critical.
    ReportedSeverityNotCritical,
    /// The judgement did not pass, or was a shadow verdict.
    GateWithheld,
    /// Acted on too recently for this fault class.
    HysteresisSuppressed,
    /// No cap declared, or the cap is spent.
    BudgetExhausted,
}

impl AuthorizationReason {
    /// The wire form.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Authorized => "authorized",
            Self::PolicyWithheld => "policy_withheld",
            Self::ReportedSeverityNotCritical => "reported_severity_not_critical",
            Self::GateWithheld => "gate_withheld",
            Self::HysteresisSuppressed => "hysteresis_suppressed",
            Self::BudgetExhausted => "budget_exhausted",
        }
    }
}

/// The answer to "may it fire".
#[derive(Debug, Clone, PartialEq)]
pub struct Authorization {
    /// Whether the action may be taken.
    pub fire: bool,
    /// The action, or `none`.
    pub action: String,
    /// Why.
    pub reason: AuthorizationReason,
    /// Whether the policy permits remediation at all.
    pub policy_permitted: bool,
    /// Whether the budget allowed it.
    pub budget_ok: bool,
    /// Whether the decision passed.
    pub gate_ok: bool,
    /// Whether the detector's severity was critical.
    pub reported_ok: bool,
    /// Restarts taken this hour.
    pub restarts_this_hour: u32,
    /// The declared cap, if any.
    pub max_restarts_per_hour: Option<u32>,
}
