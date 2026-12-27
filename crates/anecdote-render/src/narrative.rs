//! Choosing a template, filling it, and reporting the choice.

use std::error::Error;
use std::fmt;

use crate::decision::{Answer, Decision};
use crate::event::{Event, Field};
use crate::templates::{
    ClassTemplate, FaultClass, GENERIC_ID, Severity, Templates, UNCLASSIFIED_ID, bridge_word,
    lower_ascii, text_or,
};
use crate::timestamp;

/// The longest preview an anecdote carries, in characters.
///
/// The reference took the first 250 characters of the sanitized message. Characters, not bytes: 250
/// accented characters survive whole.
pub const MAX_PREVIEW_CHARS: usize = 250;

/// The question name for "would a restart help".
const QUESTION_HELP: &str = "restart_would_help";

/// The question name for "would a restart discard state".
const QUESTION_DISCARDS: &str = "restart_discards_state";

/// A restart must help at least this much, on a score in `0.0..=1.0`.
const HELP_FLOOR: f64 = 0.7;

/// A restart must discard at most this much state.
const DISCARDS_CEILING: f64 = 0.3;

/// Why a render was refused.
///
/// Every variant carries a stable [`RenderError::code`] so a caller can branch on the reason
/// without parsing a sentence. The reference raised a Python exception on most of these and
/// silently interpolated Python's rendering on the rest.
#[derive(Debug, Clone, PartialEq)]
pub enum RenderError {
    /// A field that has to be text carried something else: null, a number or a boolean.
    FieldNotText {
        /// Which field, as the event names it.
        field: &'static str,
    },
    /// The status code was not an integer. The reference compared `"500"` and `True` and raised on
    /// one of them and read the other as 1.
    StatusNotNumeric,
    /// A judgement score was not a number.
    ScoreNotNumeric {
        /// The question the score answered.
        question: &'static str,
    },
    /// A judgement answer was not an object carrying a `noul` score.
    AnswerNotObject {
        /// The question the answer answered.
        question: &'static str,
    },
    /// A judgement score was infinite or `NaN`.
    ScoreNotFinite {
        /// The question the score answered.
        question: &'static str,
    },
    /// A judgement score was outside `0.0..=1.0`.
    ScoreOutOfRange {
        /// The question the score answered.
        question: &'static str,
        /// The score itself, which a caller can show without parsing a sentence.
        value: f64,
    },
    /// A template used a placeholder this crate does not fill.
    UnknownPlaceholder {
        /// The placeholder's name, without its braces.
        name: String,
    },
    /// A template opened a placeholder that never closed.
    UnclosedPlaceholder,
}

impl RenderError {
    /// The stable code for this refusal.
    pub fn code(&self) -> &'static str {
        match self {
            RenderError::FieldNotText { .. } => "field_not_text",
            RenderError::StatusNotNumeric => "status_not_numeric",
            RenderError::ScoreNotNumeric { .. } => "score_not_numeric",
            RenderError::AnswerNotObject { .. } => "answer_not_object",
            RenderError::ScoreNotFinite { .. } => "score_not_finite",
            RenderError::ScoreOutOfRange { .. } => "score_out_of_range",
            RenderError::UnknownPlaceholder { .. } => "unknown_placeholder",
            RenderError::UnclosedPlaceholder => "unclosed_placeholder",
        }
    }
}

impl fmt::Display for RenderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenderError::FieldNotText { field } => {
                write!(formatter, "field {field} is not text")
            }
            RenderError::StatusNotNumeric => formatter.write_str("status code is not an integer"),
            RenderError::ScoreNotNumeric { question } => {
                write!(formatter, "the score for {question} is not a number")
            }
            RenderError::AnswerNotObject { question } => {
                write!(formatter, "the answer for {question} is not an object")
            }
            RenderError::ScoreNotFinite { question } => {
                write!(formatter, "the score for {question} is not finite")
            }
            RenderError::ScoreOutOfRange { question, value } => {
                write!(
                    formatter,
                    "the score for {question} is {value}, outside 0.0..=1.0"
                )
            }
            RenderError::UnknownPlaceholder { name } => {
                write!(
                    formatter,
                    "template placeholder {{{name}}} is not one this crate fills"
                )
            }
            RenderError::UnclosedPlaceholder => {
                formatter.write_str("template placeholder is never closed")
            }
        }
    }
}

impl Error for RenderError {}

/// Which step chose the template.
///
/// The reference could not say: an unknown explicit class fell through to the marker scan and hid a
/// known decision class on the way. Reporting the step makes a misspelt class visible as
/// [`Selector::Pattern`] or [`Selector::Generic`] instead of looking like a decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Selector {
    /// An explicit fault class named the class.
    ExplicitClass(FaultClass),
    /// The decision's fault class named the class.
    DecisionClass(FaultClass),
    /// The first class whose markers appear in the message, in declared order.
    Pattern(FaultClass),
    /// The literal `unclassified`.
    Unclassified,
    /// Nothing matched.
    Generic,
}

impl Selector {
    /// The name a caller can store beside an anecdote.
    pub fn as_str(self) -> &'static str {
        match self {
            Selector::ExplicitClass(_) => "explicit_class",
            Selector::DecisionClass(_) => "decision_class",
            Selector::Pattern(_) => "pattern",
            Selector::Unclassified => "unclassified",
            Selector::Generic => "generic",
        }
    }

    /// The class this step selected, when it selected one.
    pub fn class(self) -> Option<FaultClass> {
        match self {
            Selector::ExplicitClass(class)
            | Selector::DecisionClass(class)
            | Selector::Pattern(class) => Some(class),
            Selector::Unclassified | Selector::Generic => None,
        }
    }
}

impl fmt::Display for Selector {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.class() {
            Some(class) => write!(formatter, "{}:{}", self.as_str(), class.as_str()),
            None => formatter.write_str(self.as_str()),
        }
    }
}

/// How much the narrative explains.
///
/// The reference compared the verbosity against the exact string `executive`; `Executive` or
/// `EXECUTIVE` left the normal narrative alone. [`Verbosity::from_name`] keeps that behaviour: only
/// the exact names translate, and anything else is the caller's problem rather than a silent
/// substitution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Verbosity {
    /// The narrative names the time and the container.
    #[default]
    UserFriendly,
    /// The narrative is one sentence: headline, tenant, impact, guidance.
    Executive,
    /// The narrative names the time and the container. Kept because the reference named it.
    Debug,
}

impl Verbosity {
    /// The verbosity a name denotes, or `None` when the name is not one of the three.
    pub fn from_name(name: &str) -> Option<Verbosity> {
        match name {
            "user_friendly" => Some(Verbosity::UserFriendly),
            "executive" => Some(Verbosity::Executive),
            "debug" => Some(Verbosity::Debug),
            _ => None,
        }
    }

    /// The name this verbosity carries.
    pub fn as_str(self) -> &'static str {
        match self {
            Verbosity::UserFriendly => "user_friendly",
            Verbosity::Executive => "executive",
            Verbosity::Debug => "debug",
        }
    }
}

/// Everything one render reads.
///
/// [`Request::new`] sets the three that are not optional and leaves the rest at their defaults: no
/// fault class, no decision, the user-facing verbosity and no instant.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    /// The event to render.
    pub event: &'a Event<'a>,
    /// The templates and marker lists to render it with.
    pub templates: &'a Templates,
    /// The raw message, already sanitized by the caller. Capped at [`MAX_PREVIEW_CHARS`].
    pub preview: &'a str,
    /// The fault class a judgement resolved, when one did. A name, not an enum, because a misspelt
    /// name has to fall through rather than fail to compile.
    pub fault_class: Option<&'a str>,
    /// The decision gate's view, when the gate ran.
    pub decision: Option<&'a Decision<'a>>,
    /// How much the narrative explains.
    pub verbosity: Verbosity,
    /// The instant that stands in for a timestamp the event does not carry, in the same ISO-8601
    /// subset the event's timestamp uses. This crate never reads a clock; when this is `None` the
    /// fixed marker `just now` is rendered.
    pub now: Option<&'a str>,
}

impl<'a> Request<'a> {
    /// A request with an event, a template table and an already-sanitized preview.
    pub fn new(event: &'a Event<'a>, templates: &'a Templates, preview: &'a str) -> Request<'a> {
        Request {
            event,
            templates,
            preview,
            fault_class: None,
            decision: None,
            verbosity: Verbosity::UserFriendly,
            now: None,
        }
    }

    /// Set the fault class a judgement resolved.
    #[must_use]
    pub fn with_fault_class(mut self, fault_class: &'a str) -> Request<'a> {
        self.fault_class = Some(fault_class);
        self
    }

    /// Set the decision gate's view.
    #[must_use]
    pub fn with_decision(mut self, decision: &'a Decision<'a>) -> Request<'a> {
        self.decision = Some(decision);
        self
    }

    /// Set how much the narrative explains.
    #[must_use]
    pub fn with_verbosity(mut self, verbosity: Verbosity) -> Request<'a> {
        self.verbosity = verbosity;
        self
    }

    /// Set the instant that stands in for a missing timestamp.
    #[must_use]
    pub fn with_now(mut self, now: &'a str) -> Request<'a> {
        self.now = Some(now);
        self
    }
}

/// One rendered anecdote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anecdote {
    /// The template's stable identifier: a class's identifier, [`UNCLASSIFIED_ID`] or
    /// [`GENERIC_ID`].
    pub anecdote_id: &'static str,
    /// Which step chose the template.
    pub selector: Selector,
    /// The severity the headline carries.
    pub severity: Severity,
    /// `[SEVERITY] headline (Tenant: tenant)`.
    pub headline: String,
    /// The narrative, or the executive sentence.
    pub narrative: String,
    /// The sanitized preview, capped at [`MAX_PREVIEW_CHARS`] characters.
    pub sanitized_preview: String,
    /// What a customer saw.
    pub customer_impact: String,
    /// What the reader should do.
    pub resolution_guidance: String,
    /// Six bulletins at most, in this order: location, time, severity, impact, status, bridge.
    pub bulletins: Vec<String>,
    /// The log link, built from the template table's log-link template.
    pub log_url: String,
    /// Whether the anecdote asks for action.
    pub action_required: bool,
}

/// Render one event.
///
/// The steps are the contract in the crate docs: read the fields, choose a template, fill it once,
/// derive the bulletins, the link and `action_required`, and report the choice in
/// [`Anecdote::selector`]. Nothing is mutated and nothing outside the arguments is read.
///
/// # Errors
///
/// The first malformed field in this order refuses the render: the tenant, the raw message, the
/// container, the host, the status code, the bridge protocol. Then a template placeholder, then a
/// decision score. See [`RenderError`].
pub fn synthesize(request: &Request<'_>) -> Result<Anecdote, RenderError> {
    let event = request.event;
    let templates = request.templates;

    let tenant =
        text_or(event.tenant(), "global").ok_or(RenderError::FieldNotText { field: "tenant" })?;
    let raw = text_or(event.raw_message(), "").ok_or(RenderError::FieldNotText {
        field: "raw_message",
    })?;
    let container = text_or(event.container(), "workload")
        .ok_or(RenderError::FieldNotText { field: "container" })?;
    let hostname =
        text_or(event.hostname(), "host").ok_or(RenderError::FieldNotText { field: "hostname" })?;
    let status = match event.status() {
        Field::Integer(value) => value,
        Field::Absent => 500,
        Field::Text(_) | Field::Null | Field::Boolean(_) => {
            return Err(RenderError::StatusNotNumeric);
        }
    };

    // The bridge bulletin: a field that carries a value wins; otherwise the first `bridge=` marker
    // in the message supplies one, and the value `none` suppresses the bulletin either way.
    let bridge = match event.bridge_protocol() {
        Field::Text(value) if !value.is_empty() => Some(value),
        Field::Text(_) | Field::Absent | Field::Null => bridge_word(raw),
        Field::Integer(_) | Field::Boolean(_) => {
            return Err(RenderError::FieldNotText {
                field: "bridge_protocol",
            });
        }
    }
    .filter(|value| *value != "none");

    let lowered = lower_ascii(raw);
    let explicit = request.fault_class.filter(|name| !name.is_empty());
    let inherited = request
        .decision
        .and_then(|decision| decision.fault_class)
        .filter(|name| !name.is_empty());
    let target = explicit.or(inherited);

    let chosen = match target {
        Some("unclassified") => Chosen::Unclassified(templates.unclassified()),
        Some(name) => match FaultClass::from_name(name) {
            Some(class) => {
                let selector = if explicit.is_some() {
                    Selector::ExplicitClass(class)
                } else {
                    Selector::DecisionClass(class)
                };
                Chosen::Class(selector, templates.template(class))
            }
            None => scan(templates, &lowered),
        },
        None => scan(templates, &lowered),
    };
    let parts = parts(chosen, templates, status);

    let time_str = timestamp::rendered(event.timestamp(), request.now);
    let status_text = status.to_string();
    let values: [(&str, &str); 3] = [
        ("time_str", time_str.as_str()),
        ("container", container),
        ("status_code", status_text.as_str()),
    ];

    let headline = fill(parts.headline, &values)?;
    let narrative = fill(parts.narrative, &values)?;
    let impact = parts.impact.to_owned();
    let guidance = parts.guidance.to_owned();
    let log_url = fill(templates.log_url(), &values)?;

    let mut bulletins = Vec::with_capacity(6);
    bulletins.push(format!("Location: `{container}` on `{hostname}`"));
    bulletins.push(format!("Time: {time_str}"));
    bulletins.push(format!("Severity: {}", parts.severity));
    bulletins.push(format!("Customer Impact: {impact}"));
    bulletins.push(format!("Status: {guidance}"));
    if let Some(bridge) = bridge {
        bulletins.push(format!("Bridge Protocol: `{bridge}`"));
    }

    let action_required = action_required(parts.default_action, request.decision)?;

    let narrative = if request.verbosity == Verbosity::Executive {
        format!(
            "A brief {} occurred on tenant {tenant}. {impact} {guidance}",
            headline.to_lowercase()
        )
    } else {
        narrative
    };

    Ok(Anecdote {
        anecdote_id: parts.id,
        selector: parts.selector,
        severity: parts.severity,
        headline: format!("[{}] {headline} (Tenant: {tenant})", parts.severity),
        narrative,
        sanitized_preview: truncate(request.preview),
        customer_impact: impact,
        resolution_guidance: guidance,
        bulletins,
        log_url,
        action_required,
    })
}

/// The template a render uses, and the facts that come with it.
struct Parts<'t> {
    id: &'static str,
    selector: Selector,
    headline: &'t str,
    narrative: &'t str,
    impact: &'t str,
    guidance: &'t str,
    severity: Severity,
    default_action: bool,
}

/// The template one step selected.
enum Chosen<'t> {
    Class(Selector, &'t ClassTemplate),
    Unclassified(&'t ClassTemplate),
    Generic,
}

/// The first class whose markers appear in the message, in declared order.
fn scan<'t>(templates: &'t Templates, lowered: &str) -> Chosen<'t> {
    for class in FaultClass::ALL {
        if templates.matches(class, lowered) {
            return Chosen::Class(Selector::Pattern(class), templates.template(class));
        }
    }
    Chosen::Generic
}

/// The text and the defaults of the chosen template.
fn parts<'t>(chosen: Chosen<'t>, templates: &'t Templates, status: i64) -> Parts<'t> {
    match chosen {
        Chosen::Class(selector, template) => Parts {
            id: selector.class().map_or(GENERIC_ID, FaultClass::id),
            selector,
            headline: template.headline.as_str(),
            narrative: template.narrative.as_str(),
            impact: template.impact.as_str(),
            guidance: template.guidance.as_str(),
            severity: template.severity,
            default_action: template.action_required,
        },
        Chosen::Unclassified(template) => Parts {
            id: UNCLASSIFIED_ID,
            selector: Selector::Unclassified,
            headline: template.headline.as_str(),
            narrative: template.narrative.as_str(),
            impact: template.impact.as_str(),
            guidance: template.guidance.as_str(),
            severity: template.severity,
            default_action: template.action_required,
        },
        Chosen::Generic => {
            let generic = templates.generic();
            Parts {
                id: GENERIC_ID,
                selector: Selector::Generic,
                headline: generic.headline.as_str(),
                narrative: generic.narrative.as_str(),
                impact: generic.impact.as_str(),
                guidance: generic.guidance.as_str(),
                severity: if status < 500 {
                    Severity::Medium
                } else {
                    Severity::High
                },
                default_action: false,
            }
        }
    }
}

/// Fill one template, in one pass.
///
/// A substituted value is never scanned again, so a container named `{time_str}` stays
/// `{time_str}`. A `{` with no `}` is refused, and a name no value answers is refused, so a
/// template can never ship a placeholder into a customer-facing sentence.
fn fill(template: &str, values: &[(&str, &str)]) -> Result<String, RenderError> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(rest.get(..open).unwrap_or_default());
        let after = rest.get(open.saturating_add(1)..).unwrap_or_default();
        let Some(close) = after.find('}') else {
            return Err(RenderError::UnclosedPlaceholder);
        };
        let name = after.get(..close).unwrap_or_default();
        let Some((_, value)) = values.iter().find(|(key, _)| *key == name) else {
            return Err(RenderError::UnknownPlaceholder {
                name: name.to_owned(),
            });
        };
        out.push_str(value);
        rest = after.get(close.saturating_add(1)..).unwrap_or_default();
    }
    out.push_str(rest);
    Ok(out)
}

/// The first [`MAX_PREVIEW_CHARS`] characters of the caller's sanitized message.
fn truncate(text: &str) -> String {
    match text.char_indices().nth(MAX_PREVIEW_CHARS) {
        Some((cut, _)) => text.get(..cut).unwrap_or_default().to_owned(),
        None => text.to_owned(),
    }
}

/// Whether the anecdote asks for action.
///
/// The pattern's default stands unless the gate ran. A gate that ran and reports an action, a
/// satisfied threshold, or an action it would have taken asks for action; a gate that names one of
/// the three withholding reasons does not; and a gate that answered neither question about the two
/// restart scores leaves the default alone. Both scores have to be present for them to decide
/// anything, which is the reference's rule: one answer without the other never flips the default.
fn action_required(default: bool, decision: Option<&Decision<'_>>) -> Result<bool, RenderError> {
    let Some(decision) = decision else {
        return Ok(default);
    };
    if !decision.evaluated {
        return Ok(default);
    }
    if decision.effective_action() != "none"
        || decision.reason_code == Some("thresholds_satisfied")
        || decision.would_have_acted()
    {
        return Ok(true);
    }
    if matches!(
        decision.reason_code,
        Some(
            "threshold_failed"
                | "severity_not_permitted"
                | "threshold_failed_and_severity_not_permitted"
        )
    ) {
        return Ok(false);
    }
    let help = score(decision.restart_would_help, QUESTION_HELP)?;
    let discards = score(decision.restart_discards_state, QUESTION_DISCARDS)?;
    match (help, discards) {
        (Some(help), Some(discards)) => Ok(help >= HELP_FLOOR && discards <= DISCARDS_CEILING),
        _ => Ok(default),
    }
}

/// One judgement score, or the refusal that answers for a malformed one.
fn score(answer: Answer<'_>, question: &'static str) -> Result<Option<f64>, RenderError> {
    match answer {
        Answer::Absent => Ok(None),
        Answer::Noul(value) => {
            if !value.is_finite() {
                return Err(RenderError::ScoreNotFinite { question });
            }
            if !(0.0..=1.0).contains(&value) {
                return Err(RenderError::ScoreOutOfRange { question, value });
            }
            Ok(Some(value))
        }
        Answer::Text(_) => Err(RenderError::ScoreNotNumeric { question }),
        Answer::Other(_) => Err(RenderError::AnswerNotObject { question }),
    }
}
