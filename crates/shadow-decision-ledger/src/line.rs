//! The line itself: one slot per declared field, and no other slot.
//!
//! # The property
//!
//! A [`LedgerLine`] holds `[Option<Value>; Field::COUNT]` - one slot for each field
//! [`Field::ALL`] declares, indexed by the field, and nothing else. That is the whole of the
//! mechanism behind "the format structurally excludes raw content":
//!
//! - there is no field for a message, a payload or a preview, so there is no slot to write one into;
//! - the array has no spare room: it is exactly as long as the declared field set, so a caller cannot
//!   add a thirty-second name;
//! - [`LedgerLine::build`] is the only function that produces a line, and it fills the slots from a
//!   [`Decision`], a [`RuleOutcome`] and an [`Envelope`] - three types none of which has a place to
//!   keep an event's content. A caller holding a log line has nothing to pass it to. It is not passed
//!   in and then dropped: it cannot be passed in.
//!
//! Nothing is filtered, either, and that is the point of building it this way rather than by
//! subtracting. A filter is a promise that the next field somebody adds will be filtered too; a slot
//! that does not exist is not a promise.
//!
//! # Order and bytes
//!
//! The slots render in [`Field::ALL`] order, which is a declaration and not a map's iteration or an
//! alphabet. Every list in a line is held sorted and duplicate-free, and every value renders as a
//! function of itself, so two lines built from the same decision, rule outcome and envelope are the
//! same bytes - and two lines built from the same decision assembled in a different order are the
//! same bytes too.
//!
//! # The bound
//!
//! A line is held to [`MAX_LINE_CHARS`] bytes, and a decision that would produce a longer one is
//! refused ([`Refusal::LineOverBound`]) rather than written with a field quietly missing. The
//! behaviour this replaces dropped the answer set and *added* a field saying so; a field outside the
//! allow-list is exactly what this format cannot carry, so the caller drops what does not fit
//! ([`Decision::without_answers`]) and builds again.

use std::fmt;

use crate::Refusal;
use crate::decision::{Answer, Decision, Threshold};
use crate::envelope::Envelope;
use crate::field::Field;
use crate::rule::{Agreement, Disagreement, RuleOutcome};
use crate::text::{Confidence, Token};
use crate::value::Value;

/// The longest a rendered line may be, in bytes.
pub const MAX_LINE_CHARS: usize = 4000;

/// One line of the ledger: a shadow decision, the rule that ran, and whether they agreed.
///
/// Private fields, one constructor, no `Default`, no `From` and no setter. A value of this type can
/// only come from [`LedgerLine::build`], and the fields it carries are exactly the declared field set.
#[derive(Debug, Clone, PartialEq)]
pub struct LedgerLine {
    fields: [Option<Value>; Field::COUNT],
}

impl LedgerLine {
    /// Build one line from a decision, the rule that ran, and the envelope it is filed under.
    ///
    /// # Errors
    ///
    /// - [`Refusal::DuplicateEntry`] when two answers name the same question, or two thresholds name
    ///   the same threshold: the line would not say which applies, and picking one would be inventing
    ///   the decision;
    /// - [`Refusal::LineOverBound`] when the rendered line would pass [`MAX_LINE_CHARS`];
    /// - [`Refusal::MalformedValue`] when a threshold's value is not a finite number, when an acting
    ///   verdict names `none` as its action, or when a verdict that answered carries
    ///   `decision_unavailable: true` — see [`check_verdict`].
    pub fn build(
        decision: &Decision,
        rule: &RuleOutcome,
        envelope: &Envelope,
    ) -> Result<Self, Refusal> {
        check_verdict(decision)?;
        let agreement = Agreement::between(&decision.verdict, rule);
        let mut line = Self {
            fields: std::array::from_fn(|_| None),
        };

        line.set(Field::Ts, Some(Value::text(envelope.ts.as_str())));
        line.set(
            Field::TenantId,
            Some(Value::text(envelope.tenant_id.as_str())),
        );
        line.set(Field::Organization, text(&envelope.organization));
        line.set(Field::Container, text(&envelope.container));
        line.set(Field::StateMode, text(&decision.state_mode));
        line.set(Field::DecisionId, text(&decision.decision_id));
        line.set(Field::StateFingerprint, text(&decision.state_fingerprint));
        line.set(Field::ModelVersion, text(&decision.model_version));
        line.set(Field::QuestionsVersion, text(&decision.questions_version));
        line.set(Field::ReasonCode, text(&decision.reason_code));
        line.set(Field::ReasonSummary, text(&decision.reason_summary));
        line.set(Field::ReasonDetailRef, text(&decision.reason_detail_ref));
        line.set(Field::FailedChecks, Some(checks(&decision.failed_checks)));
        line.set(
            Field::ThresholdsApplied,
            Some(thresholds(&decision.thresholds_applied)?),
        );
        line.set(Field::WouldBeAction, action(decision));
        line.set(Field::WouldBeCode, text(&decision.would_be_code));
        line.set(Field::Evaluated, decision.evaluated.map(Value::flag));
        line.set(Field::Escalated, decision.escalated.map(Value::flag));
        line.set(Field::DecisionUnavailable, unavailable(decision));
        line.set(Field::Severity, text(&decision.severity));
        line.set(Field::FaultClass, text(&decision.fault_class));
        line.set(
            Field::SeverityConfidence,
            decision.severity_confidence.and_then(maybe_real),
        );
        line.set(
            Field::ClassConfidence,
            decision.class_confidence.and_then(maybe_real),
        );
        line.set(Field::Answers, Some(answers(decision)?));
        line.set(Field::LatencyMs, decision.latency_ms.map(Value::integer));
        line.set(Field::Usage, decision.usage.map(usage));
        line.set(Field::RuleOutcome, Some(outcome(rule)));
        line.set(Field::Agreement, agreement.as_flag().map(Value::flag));
        line.set(
            Field::DisagreementType,
            agreement.disagreement_type().map(Value::text),
        );
        line.set(Field::PolicySource, text(&decision.policy_source));
        line.set(
            Field::ArchiveSource,
            Some(Value::text(envelope.archive.source().label())),
        );

        let chars = line.to_string().len();
        if chars > MAX_LINE_CHARS {
            return Err(Refusal::LineOverBound {
                chars,
                bound: MAX_LINE_CHARS,
            });
        }
        Ok(line)
    }

    /// What is in one field's slot, when anything is.
    #[must_use]
    pub fn field(&self, field: Field) -> Option<&Value> {
        self.fields[field.index()].as_ref()
    }

    /// Every field and its slot, in the order a line carries them.
    pub fn fields(&self) -> impl Iterator<Item = (Field, Option<&Value>)> {
        Field::ALL
            .into_iter()
            .map(|field| (field, self.field(field)))
    }

    /// The agreement this line records, read back out of its own slots.
    ///
    /// A line cannot report one agreement and carry another: this reads the `agreement` and
    /// `disagreement_type` slots, which are the ones a reader reads.
    #[must_use]
    pub fn agreement(&self) -> Agreement {
        let recorded = self.field(Field::Agreement).and_then(Value::as_flag);
        let word = self.field(Field::DisagreementType).and_then(Value::as_text);
        match (recorded, word) {
            (Some(true), _) => Agreement::Agree,
            (Some(false), Some(label)) if label == Disagreement::GateWithholds.label() => {
                Agreement::Disagree(Disagreement::GateWithholds)
            }
            (Some(false), Some(label)) if label == Disagreement::GateWouldAct.label() => {
                Agreement::Disagree(Disagreement::GateWouldAct)
            }
            _ => Agreement::Unknown,
        }
    }

    /// Write one slot. Private: the builder is the only caller, and the only writer.
    fn set(&mut self, field: Field, value: Option<Value>) {
        self.fields[field.index()] = value;
    }
}

impl fmt::Display for LedgerLine {
    /// One compact JSON object, its fields in [`Field::ALL`] order.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("{")?;
        for (index, (field, value)) in self.fields().enumerate() {
            if index > 0 {
                f.write_str(",")?;
            }
            write!(f, "\"{}\":", field.name())?;
            match value {
                Some(value) => value.fmt(f)?,
                None => f.write_str("null")?,
            }
        }
        f.write_str("}")
    }
}

/// A one-token slot.
fn text<T: AsRef<str>>(token: &Option<T>) -> Option<Value> {
    token.as_ref().map(|token| Value::text(token.as_ref()))
}

/// A confidence's slot.
fn maybe_real(confidence: Confidence) -> Option<Value> {
    Value::real(confidence.value())
}

/// What the gate would have done, as the line records it: the action's label, `none`, or nothing.
fn action(decision: &Decision) -> Option<Value> {
    if let Some(label) = decision.verdict.action() {
        return Some(Value::text(label.as_str()));
    }
    decision.verdict.is_available().then(|| Value::text("none"))
}

/// Refuse a decision whose verdict slots would contradict its agreement.
///
/// [`Verdict::Act`] is a public tuple variant, so a caller can build one that never went through
/// [`Verdict::act`] and carry `none` — the spelling of a withholding — as an action label. A line
/// recording that says the gate acted under an action it named `none`, while its agreement was
/// computed from a verdict that acted: one line, two answers, and a reader recomputing from the
/// slots would reach a different verdict from the recorded one.
///
/// The variant's payload cannot be made private without changing the type, so the one place a line
/// is written is where it is refused.
///
/// The same reasoning covers `decision_unavailable`: a verdict that answered and a flag saying it did
/// not are one contradiction, and it is refused rather than silently rewritten, because a caller that
/// disagrees with its own verdict has a bug a quiet repair would hide.
fn check_verdict(decision: &Decision) -> Result<(), Refusal> {
    let names_none = decision
        .verdict
        .action()
        .filter(|label| label.as_str().eq_ignore_ascii_case("none"));
    if let Some(label) = names_none {
        return Err(Refusal::MalformedValue {
            field: "action label",
            found: label.to_string(),
            problem: "it says none, which is a verdict of withholding rather than an action",
        });
    }
    if decision.verdict.is_available() && decision.decision_unavailable == Some(true) {
        return Err(Refusal::MalformedValue {
            field: "decision_unavailable",
            found: "true".to_owned(),
            problem: "the verdict answered, so the gate was not unavailable",
        });
    }
    Ok(())
}

/// Whether the gate was unavailable, as the verdict shows.
///
/// A verdict of no-answer always records `true`, whatever the decision's own flag said: the two are
/// one fact and the verdict is the one the agreement was computed from. An available verdict cannot
/// reach here carrying `true` — [`check_verdict`] refuses that — so the recorded flag never
/// contradicts the verdict beside it.
fn unavailable(decision: &Decision) -> Option<Value> {
    if !decision.verdict.is_available() {
        return Some(Value::flag(true));
    }
    decision.decision_unavailable.map(Value::flag)
}

/// The failed checks, sorted and duplicate-free.
fn checks(checks: &[Token]) -> Value {
    let mut names: Vec<&str> = checks.iter().map(Token::as_str).collect();
    names.sort_unstable();
    names.dedup();
    Value::list(names.into_iter().map(Value::text))
}

/// The thresholds, as an object in name order.
fn thresholds(thresholds: &[Threshold]) -> Result<Value, Refusal> {
    let mut sorted: Vec<&Threshold> = thresholds.iter().collect();
    sorted.sort_by(|left, right| left.name().cmp(right.name()));
    let mut entries: Vec<(String, Value)> = Vec::new();
    let mut previous: Option<&str> = None;
    for threshold in sorted {
        if previous == Some(threshold.name().as_str()) {
            return Err(Refusal::DuplicateEntry {
                field: "threshold",
                found: threshold.name().to_string(),
            });
        }
        previous = Some(threshold.name().as_str());
        let value = Value::real(threshold.value()).ok_or_else(|| Refusal::MalformedValue {
            field: "threshold value",
            found: format!("{}", threshold.value()),
            problem: "it is not a finite number",
        })?;
        entries.push((threshold.name().to_string(), value));
    }
    Ok(Value::object(entries))
}

/// The answer set, sorted by question.
fn answers(decision: &Decision) -> Result<Value, Refusal> {
    let mut sorted: Vec<&Answer> = decision.answers.iter().collect();
    sorted.sort_by(|left, right| left.question().cmp(right.question()));
    let mut rows: Vec<Value> = Vec::new();
    let mut previous: Option<&str> = None;
    for answer in sorted {
        if previous == Some(answer.question().as_str()) {
            return Err(Refusal::DuplicateEntry {
                field: "question",
                found: answer.question().to_string(),
            });
        }
        previous = Some(answer.question().as_str());
        let confidence = answer
            .confidence()
            .and_then(maybe_real)
            .unwrap_or_else(Value::null);
        rows.push(Value::object([
            (
                "question".to_owned(),
                Value::text(answer.question().as_str()),
            ),
            ("choice".to_owned(), Value::text(answer.choice().as_str())),
            ("confidence".to_owned(), confidence),
        ]));
    }
    Ok(Value::list(rows))
}

/// What the rule that ran did, in the order this object's entry list declares.
fn outcome(rule: &RuleOutcome) -> Value {
    Value::object([
        (
            "dispatched_to".to_owned(),
            Value::list(
                rule.dispatched()
                    .iter()
                    .map(|each| Value::text(each.as_str())),
            ),
        ),
        (
            "remediation_triggered".to_owned(),
            Value::flag(rule.acted()),
        ),
        (
            "remediation_actions".to_owned(),
            Value::list(
                rule.remediation_actions()
                    .iter()
                    .map(|each| Value::text(each.as_str())),
            ),
        ),
    ])
}

/// What the model reported using.
fn usage(usage: crate::decision::Usage) -> Value {
    Value::object([
        (
            "input_tokens".to_owned(),
            Value::integer(usage.input_tokens),
        ),
        (
            "output_tokens".to_owned(),
            Value::integer(usage.output_tokens),
        ),
    ])
}
