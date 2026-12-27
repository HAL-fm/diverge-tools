//! What a gate decided, in the shapes a line can carry.
//!
//! A [`Decision`] is the gate's own account of one evaluation: what it would have done, on what
//! grounds, with what confidence, at which model and question-set version. It is an input record, so
//! its fields are public and it is built with `..Decision::default()`; the discipline is in the
//! types rather than in a constructor, because a token cannot be a log line and a
//! [`Confidence`](crate::Confidence) cannot be `1.4` no matter which struct field it is assigned to.
//!
//! There is no field here for the event a decision was made about. A decision is *about* an event,
//! and the part of the event a ledger needs - which container it came from, which tenant, which
//! organization - is the [`Envelope`](crate::Envelope) the caller supplies beside it. What is
//! deliberately missing is the event itself: the message, the payload, the preview. A caller holding
//! one has nothing in this crate to hand it to.
//!
//! # The verdict
//!
//! [`Verdict`] is what the gate would have done, and it is three-valued because a gate that did not
//! answer is not a gate that answered "nothing":
//!
//! | the verdict | the line's `would_be_action` | agreement |
//! |---|---|---|
//! | [`Verdict::Act`] | the action's label | agrees or disagrees with the rule |
//! | [`Verdict::Withhold`] | `none` | agrees or disagrees with the rule |
//! | [`Verdict::Unavailable`] | absent | [`Agreement::Unknown`](crate::Agreement::Unknown) |
//!
//! The action's label lives inside the verdict rather than beside it. One value cannot say two
//! things, so a decision cannot claim to withhold and carry an action at the same time.

use crate::Refusal;
use crate::text::{Confidence, Text, Token};

/// What the gate would have done.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Verdict {
    /// It would have acted, under this label.
    Act(Token),
    /// It would have done nothing.
    Withhold,
    /// It did not answer.
    #[default]
    Unavailable,
}

impl Verdict {
    /// A verdict of acting, under the label the gate gave.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedValue`] with `field: "action label"`: the label is not a
    /// [`Token`](crate::Token), or it is `none`, which is a verdict of withholding spelled as an
    /// action. The two are different facts and the format keeps them apart.
    pub fn act(label: &str) -> Result<Self, Refusal> {
        let label = Token::parse(label).map_err(as_label)?;
        if label.as_str().eq_ignore_ascii_case("none") {
            return Err(Refusal::MalformedValue {
                field: "action label",
                found: label.to_string(),
                problem: "it says none, which is a verdict of withholding rather than an action",
            });
        }
        Ok(Self::Act(label))
    }

    /// A verdict of doing nothing.
    #[must_use]
    pub const fn withhold() -> Self {
        Self::Withhold
    }

    /// No verdict: the gate could not answer.
    #[must_use]
    pub const fn unavailable() -> Self {
        Self::Unavailable
    }

    /// The action's label, when the gate would have acted.
    #[must_use]
    pub fn action(&self) -> Option<&Token> {
        match self {
            Self::Act(label) => Some(label),
            _ => None,
        }
    }

    /// Whether the gate answered at all.
    #[must_use]
    pub const fn is_available(&self) -> bool {
        !matches!(self, Self::Unavailable)
    }

    /// Whether the gate would have acted.
    #[must_use]
    pub const fn would_act(&self) -> bool {
        matches!(self, Self::Act(_))
    }
}

/// A token refusal, re-read as a refusal about the action label it was read for.
///
/// An operator needs to know which slot the producer got wrong, and the slot here is the verdict, not
/// the token underneath it.
fn as_label(refusal: Refusal) -> Refusal {
    match refusal {
        Refusal::MalformedValue { found, problem, .. } => Refusal::MalformedValue {
            field: "action label",
            found,
            problem,
        },
        other => other,
    }
}

/// One answer the gate gave, per question.
///
/// A question name, the choice made and the confidence in it: three tokens and a number. An answer's
/// choice is a token rather than prose because a ledger line records *which* answer was given, and the
/// reasoning behind it is the summary's job.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    question: Token,
    choice: Token,
    confidence: Option<Confidence>,
}

impl Answer {
    /// An answer with no confidence attached.
    #[must_use]
    pub const fn new(question: Token, choice: Token) -> Self {
        Self {
            question,
            choice,
            confidence: None,
        }
    }

    /// The same answer with the confidence the gate reported.
    #[must_use]
    pub const fn with_confidence(mut self, confidence: Confidence) -> Self {
        self.confidence = Some(confidence);
        self
    }

    /// The question this answers.
    #[must_use]
    pub const fn question(&self) -> &Token {
        &self.question
    }

    /// The choice made.
    #[must_use]
    pub const fn choice(&self) -> &Token {
        &self.choice
    }

    /// The confidence, when the gate reported one.
    #[must_use]
    pub const fn confidence(&self) -> Option<Confidence> {
        self.confidence
    }
}

/// One threshold the gate applied: a name and the value it was set to.
///
/// Private, because the value has to be a finite real: a threshold of `NaN` is not a threshold, and a
/// caller that wrote one would otherwise carry it into a line.
#[derive(Debug, Clone, PartialEq)]
pub struct Threshold {
    name: Token,
    value: f64,
}

impl Threshold {
    /// A threshold, refusing a value that is not a finite number.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedValue`] with `field: "threshold value"`: the number is not finite.
    pub fn new(name: Token, value: f64) -> Result<Self, Refusal> {
        if !value.is_finite() {
            return Err(Refusal::MalformedValue {
                field: "threshold value",
                found: format!("{value}"),
                problem: "it is not a finite number",
            });
        }
        Ok(Self { name, value })
    }

    /// The threshold's name.
    #[must_use]
    pub const fn name(&self) -> &Token {
        &self.name
    }

    /// The threshold's value.
    #[must_use]
    pub const fn value(&self) -> f64 {
        self.value
    }
}

/// What the gate's model reported it used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// Tokens read.
    pub input_tokens: u64,
    /// Tokens written.
    pub output_tokens: u64,
}

/// What a gate decided about one event.
///
/// Built with `..Decision::default()`, which is a decision with no verdict and nothing else - the
/// honest default, because a decision nobody filled in is one that did not answer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Decision {
    /// What it would have done, or that it did not answer.
    pub verdict: Verdict,
    /// The identifier the gate minted.
    pub decision_id: Option<Token>,
    /// A fingerprint of the state it evaluated.
    pub state_fingerprint: Option<Token>,
    /// The model version it ran.
    pub model_version: Option<Token>,
    /// The question-set version it ran.
    pub questions_version: Option<Token>,
    /// The code its reasoning settled on.
    pub reason_code: Option<Token>,
    /// One bounded sentence about the reasoning.
    pub reason_summary: Option<Text>,
    /// A pointer to the fuller reasoning, held by the caller.
    pub reason_detail_ref: Option<Token>,
    /// The checks it found wanting, by name. Held sorted and duplicate-free in a line.
    pub failed_checks: Vec<Token>,
    /// The thresholds it applied. Held sorted by name in a line.
    pub thresholds_applied: Vec<Threshold>,
    /// The code that would have accompanied the action.
    pub would_be_code: Option<Token>,
    /// Whether it reached a verdict at all.
    pub evaluated: Option<bool>,
    /// Whether it escalated.
    pub escalated: Option<bool>,
    /// Whether it was unable to answer.
    pub decision_unavailable: Option<bool>,
    /// The severity it read.
    pub severity: Option<Token>,
    /// The fault class it read.
    pub fault_class: Option<Token>,
    /// Its confidence in the severity.
    pub severity_confidence: Option<Confidence>,
    /// Its confidence in the fault class.
    pub class_confidence: Option<Confidence>,
    /// The answers it gave, one per question. Held sorted by question in a line.
    pub answers: Vec<Answer>,
    /// How long it took, in milliseconds, as the caller measured it.
    pub latency_ms: Option<u64>,
    /// What its model reported using.
    pub usage: Option<Usage>,
    /// Where its policy came from.
    pub policy_source: Option<Token>,
    /// The mode it was asked to evaluate in, spelled by the caller.
    pub state_mode: Option<Token>,
}

impl Decision {
    /// The same decision with its answers dropped.
    ///
    /// The answer set is the part of a decision that grows, so it is the part a caller drops when a
    /// line would otherwise pass the bound. It is dropped here, by the caller, and the line is built
    /// again from scratch: nothing is half-written and no field is invented to say so.
    #[must_use]
    pub fn without_answers(mut self) -> Self {
        self.answers = Vec::new();
        self
    }
}
