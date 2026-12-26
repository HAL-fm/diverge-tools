//! Policy, as data: what the tenant declared, parsed strictly.
//!
//! Every field here is parsed with a type, and a wrong type is a refusal rather than a default. That
//! matters in one direction only: a policy that fails to parse stops the gate, while a policy that
//! silently defaulted would grant whatever the operator meant to withhold. The reference read the same
//! document through Python's truthiness, where `enabled: "false"` is true.
//!
//! Unknown *threshold* names are refused as well. A typo like `min_severity_conf` would otherwise load
//! cleanly and quietly not apply, which is the direction that turns a withheld action into a taken one.

use std::collections::BTreeMap;

use serde_json::{Map, Value as Json};

/// The numeric thresholds for one action.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Thresholds {
    /// The least confidence the severity judgement must carry.
    pub min_severity_confidence: Option<f64>,
    /// The least value "a restart would help" must carry.
    pub min_restart_would_help: Option<f64>,
    /// The most value "a restart discards state" may carry.
    pub max_restart_discards_state: Option<f64>,
    /// The least value "this clears on its own" must carry, when the question is asked.
    pub min_is_transient: Option<f64>,
}

impl Thresholds {
    /// Whether every threshold is absent — a declared action with nothing to check.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.min_severity_confidence.is_none()
            && self.min_restart_would_help.is_none()
            && self.max_restart_discards_state.is_none()
            && self.min_is_transient.is_none()
    }

    /// The name of the first threshold that is not a probability in `[0, 1]`, if any.
    ///
    /// A threshold of `NaN` compares false against everything, so it would withhold nothing; a threshold of
    /// `7.0` would withhold everything. Neither is a policy, and both are refused.
    #[must_use]
    pub fn invalid(&self) -> Option<&'static str> {
        let values = [
            ("min_severity_confidence", self.min_severity_confidence),
            ("min_restart_would_help", self.min_restart_would_help),
            (
                "max_restart_discards_state",
                self.max_restart_discards_state,
            ),
            ("min_is_transient", self.min_is_transient),
        ];
        values.into_iter().find_map(|(name, value)| match value {
            Some(value) if !(value.is_finite() && (0.0..=1.0).contains(&value)) => Some(name),
            _ => None,
        })
    }

    /// The thresholds as the ledger records them.
    #[must_use]
    pub fn to_json(&self) -> BTreeMap<String, f64> {
        let mut out = BTreeMap::new();
        for (name, value) in [
            ("min_severity_confidence", self.min_severity_confidence),
            ("min_restart_would_help", self.min_restart_would_help),
            (
                "max_restart_discards_state",
                self.max_restart_discards_state,
            ),
            ("min_is_transient", self.min_is_transient),
        ] {
            if let Some(value) = value {
                out.insert(name.to_owned(), value);
            }
        }
        out
    }
}

/// What to do with a judgement that failed a threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnLowConfidence {
    /// Ask a human. The default, because it is the one that spends a human's attention rather than a
    /// customer's availability.
    Escalate,
    /// Do not ask a human; route the record only.
    RouteOnly,
}

impl OnLowConfidence {
    /// The wire form.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Escalate => "escalate",
            Self::RouteOnly => "route_only",
        }
    }
}

/// The gate's own configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct GatePolicy {
    /// Whether the gate may act at all. Shadow evaluation runs regardless.
    pub enabled: bool,
    /// The pinned model version.
    pub model: Option<String>,
    /// The state mode the tenant declared. There is no default: see `payload-boundary`.
    pub state_mode: Option<String>,
    /// The question set version, when the tenant pinned one.
    pub questions_version: Option<String>,
    /// Thresholds by action name.
    pub thresholds: BTreeMap<String, Thresholds>,
    /// The severities a judgement must carry to be actionable, when the tenant narrowed them.
    pub allowed_severities: Option<Vec<String>>,
    /// What to do with a failed threshold.
    pub on_low_confidence: OnLowConfidence,
}

impl Default for GatePolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            model: None,
            state_mode: None,
            questions_version: None,
            thresholds: BTreeMap::new(),
            allowed_severities: None,
            on_low_confidence: OnLowConfidence::Escalate,
        }
    }
}

/// A tenant policy.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Policy {
    /// Who the policy belongs to.
    pub tenant_id: Option<String>,
    /// Whether the tenant permits automatic remediation at all.
    pub auto_remediation_enabled: bool,
    /// What a permitted remediation would do.
    pub target_action: String,
    /// The hourly cap. Absent is not unlimited: see [`crate::authorize_remediation`].
    pub max_restarts_per_hour: Option<u32>,
    /// The gate's configuration.
    pub gate: GatePolicy,
}

/// Why a policy could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyError {
    /// Where, and what was found.
    pub detail: String,
}

impl PolicyError {
    fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for PolicyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.detail)
    }
}

impl std::error::Error for PolicyError {}

const THRESHOLD_NAMES: [&str; 4] = [
    "min_severity_confidence",
    "min_restart_would_help",
    "max_restart_discards_state",
    "min_is_transient",
];

impl Policy {
    /// Read a policy document.
    ///
    /// # Errors
    /// [`PolicyError`] for a document that is not an object, or any field of the wrong type, including
    /// an unknown threshold name inside a threshold block.
    pub fn from_json(raw: &Json) -> Result<Self, PolicyError> {
        let object = raw
            .as_object()
            .ok_or_else(|| PolicyError::new("the policy is not a mapping"))?;

        let auto = section(object, "auto_remediation")?;
        let gate_raw = section(object, "decision_gate")?;

        let target_action = match auto.get("target_action") {
            Some(Json::String(action)) => action.clone(),
            Some(Json::Null) | None => "none".to_owned(),
            Some(_) => {
                return Err(PolicyError::new(
                    "auto_remediation.target_action is not a string",
                ));
            }
        };
        let max_restarts_per_hour = match auto.get("max_restarts_per_hour") {
            Some(Json::Number(number)) => {
                let value = number.as_i64().ok_or_else(|| {
                    PolicyError::new("auto_remediation.max_restarts_per_hour is not a whole number")
                })?;
                Some(u32::try_from(value).map_err(|_| {
                    PolicyError::new("auto_remediation.max_restarts_per_hour is negative")
                })?)
            }
            Some(Json::Null) | None => None,
            Some(_) => {
                return Err(PolicyError::new(
                    "auto_remediation.max_restarts_per_hour is not a number",
                ));
            }
        };

        let allowed_severities = match gate_raw.get("allowed_severities") {
            Some(Json::Array(values)) => {
                let mut severities = Vec::new();
                for value in values {
                    let text = value.as_str().ok_or_else(|| {
                        PolicyError::new("decision_gate.allowed_severities holds a non-string")
                    })?;
                    severities.push(text.to_owned());
                }
                Some(severities)
            }
            Some(Json::Null) | None => None,
            Some(_) => {
                return Err(PolicyError::new(
                    "decision_gate.allowed_severities is not a list",
                ));
            }
        };

        let on_low_confidence = match gate_raw.get("on_low_confidence") {
            Some(Json::String(mode)) => match mode.as_str() {
                "escalate" => OnLowConfidence::Escalate,
                "route_only" => OnLowConfidence::RouteOnly,
                other => {
                    return Err(PolicyError::new(format!(
                        "decision_gate.on_low_confidence is '{other}'; expected escalate or route_only"
                    )));
                }
            },
            Some(Json::Null) | None => OnLowConfidence::Escalate,
            Some(_) => {
                return Err(PolicyError::new(
                    "decision_gate.on_low_confidence is not a string",
                ));
            }
        };

        let mut thresholds = BTreeMap::new();
        match gate_raw.get("thresholds") {
            Some(Json::Object(blocks)) => {
                for (action, block) in blocks {
                    thresholds.insert(action.clone(), thresholds_for(action, block)?);
                }
            }
            Some(Json::Null) | None => {}
            Some(_) => {
                return Err(PolicyError::new(
                    "decision_gate.thresholds is not a mapping",
                ));
            }
        }

        Ok(Self {
            tenant_id: text(object, "tenant_id")?,
            auto_remediation_enabled: boolean(&auto, "enabled", "auto_remediation")?
                .unwrap_or(false),
            target_action,
            max_restarts_per_hour,
            gate: GatePolicy {
                enabled: boolean(&gate_raw, "enabled", "decision_gate")?.unwrap_or(false),
                model: text(&gate_raw, "model")?,
                state_mode: text(&gate_raw, "state_mode")?,
                questions_version: text(&gate_raw, "questions_version")?,
                thresholds,
                allowed_severities,
                on_low_confidence,
            },
        })
    }

    /// Whether remediation is permitted at all, and for which action.
    ///
    /// An enabled block with no action is not permission: there is nothing to permit.
    #[must_use]
    pub fn remediation(&self) -> Option<&str> {
        let action = self.target_action.trim();
        (self.auto_remediation_enabled && !action.is_empty() && action != "none")
            .then_some(self.target_action.as_str())
    }

    /// The thresholds declared for an action.
    #[must_use]
    pub fn thresholds_for(&self, action: &str) -> Thresholds {
        self.gate
            .thresholds
            .get(action)
            .cloned()
            .unwrap_or_default()
    }
}

fn thresholds_for(action: &str, raw: &Json) -> Result<Thresholds, PolicyError> {
    let block = raw
        .as_object()
        .ok_or_else(|| PolicyError::new(format!("thresholds for '{action}' is not a mapping")))?;
    let mut thresholds = Thresholds::default();
    for (name, value) in block {
        if !THRESHOLD_NAMES.contains(&name.as_str()) {
            return Err(PolicyError::new(format!(
                "thresholds for '{action}' names an unknown check '{name}'; a threshold that does not apply is an action that is not withheld"
            )));
        }
        let number = match value {
            Json::Number(number) => number.as_f64().ok_or_else(|| {
                PolicyError::new(format!("thresholds.{action}.{name} is not a number"))
            })?,
            Json::Null => continue,
            _ => {
                return Err(PolicyError::new(format!(
                    "thresholds.{action}.{name} is not a number"
                )));
            }
        };
        if !(number.is_finite() && (0.0..=1.0).contains(&number)) {
            return Err(PolicyError::new(format!(
                "thresholds.{action}.{name} is {number}, which is not a probability in [0, 1]"
            )));
        }
        match name.as_str() {
            "min_severity_confidence" => thresholds.min_severity_confidence = Some(number),
            "min_restart_would_help" => thresholds.min_restart_would_help = Some(number),
            "max_restart_discards_state" => thresholds.max_restart_discards_state = Some(number),
            "min_is_transient" => thresholds.min_is_transient = Some(number),
            _ => unreachable!("the name was checked against THRESHOLD_NAMES"),
        }
    }
    Ok(thresholds)
}

fn section(object: &Map<String, Json>, key: &str) -> Result<Map<String, Json>, PolicyError> {
    match object.get(key) {
        Some(Json::Object(section)) => Ok(section.clone()),
        Some(Json::Null) | None => Ok(Map::new()),
        Some(_) => Err(PolicyError::new(format!("{key} is not a mapping"))),
    }
}

fn text(object: &Map<String, Json>, key: &str) -> Result<Option<String>, PolicyError> {
    match object.get(key) {
        Some(Json::String(text)) => Ok(Some(text.clone())),
        Some(Json::Null) | None => Ok(None),
        Some(_) => Err(PolicyError::new(format!("{key} is not a string"))),
    }
}

fn boolean(
    object: &Map<String, Json>,
    key: &str,
    where_: &str,
) -> Result<Option<bool>, PolicyError> {
    match object.get(key) {
        Some(Json::Bool(value)) => Ok(Some(*value)),
        Some(Json::Null) | None => Ok(None),
        Some(_) => Err(PolicyError::new(format!("{where_}.{key} is not a boolean"))),
    }
}
