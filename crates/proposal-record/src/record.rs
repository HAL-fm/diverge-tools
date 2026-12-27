//! The record: one proposal, one document, one set of bytes.
//!
//! [`Proposal`] is what the caller measured; [`Record`] is what an auditor reads. Building a record
//! from a proposal cannot fail, because every part of a proposal was validated when it was
//! constructed.
//!
//! There is exactly one [`Record`] and therefore exactly one document. The reference builds a
//! record, writes it to a file, and only then lets `emit` add `source` (lines 134-137 vs 51-53), so
//! the file and the log disagree; here [`Record::to_json`] and [`Record::to_json_pretty`] are two
//! layouts of the same values, and a supplied source is in both (gotcha 1).

use crate::call::{Call, CallOutcome};
use crate::elapsed::Elapsed;
use crate::message::Message;
use crate::mode::RunMode;
use crate::model::ModelResult;
use crate::source::Source;
use crate::time::Timestamp;
use crate::value::{Decimal, Map, Value};

/// The event this record describes.
pub const EVENT: &str = "tool_call";

/// The query recorded when there is neither a body nor a subject.
pub use crate::message::EMPTY_QUERY;

/// What the proposal amounts to, read from the calls and from nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordOutcome {
    /// The model proposed no calls: there is no outcome to read, and the record says so instead of
    /// leaving a reader to notice the empty list.
    NoProposal,
    /// One outcome per call, in the model's order.
    Calls(Vec<CallOutcome>),
}

impl RecordOutcome {
    /// The outcomes, empty when the model proposed nothing.
    #[must_use]
    pub fn outcomes(&self) -> &[CallOutcome] {
        match self {
            RecordOutcome::NoProposal => &[],
            RecordOutcome::Calls(outcomes) => outcomes,
        }
    }

    /// Whether the model proposed nothing.
    #[must_use]
    pub fn is_no_proposal(&self) -> bool {
        matches!(self, RecordOutcome::NoProposal)
    }

    /// The wire form: `no_proposal`, or an array of call outcomes.
    #[must_use]
    pub fn to_value(&self) -> Value {
        match self {
            RecordOutcome::NoProposal => Value::from("no_proposal"),
            RecordOutcome::Calls(outcomes) => Value::Array(
                outcomes
                    .iter()
                    .map(|outcome| Value::from(outcome.as_str()))
                    .collect(),
            ),
        }
    }
}

/// Everything a record is built from, as the caller measured it.
///
/// A proposal is plain data with no clock, no file and no model behind it: the caller parsed the
/// message, chose the mode, ran the model, timed it, read the instant and, if it has one, named
/// itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    /// When the proposal happened, as the caller states it.
    pub at: Timestamp,
    /// The message that prompted it.
    pub message: Message,
    /// The mode that was in force.
    pub run_mode: RunMode,
    /// What the model answered.
    pub model: ModelResult,
    /// How long the model took.
    pub elapsed: Elapsed,
    /// Who produced the record, when the caller says.
    pub source: Option<Source>,
}

impl Proposal {
    /// A proposal with no source. The `source` key is then absent from the record (gotcha 9).
    #[must_use]
    pub fn new(
        at: Timestamp,
        message: Message,
        run_mode: RunMode,
        model: ModelResult,
        elapsed: Elapsed,
    ) -> Self {
        Self {
            at,
            message,
            run_mode,
            model,
            elapsed,
            source: None,
        }
    }

    /// The same proposal, attributed to a named source.
    #[must_use]
    pub fn with_source(mut self, source: Source) -> Self {
        self.source = Some(source);
        self
    }
}

/// One auditable record of one proposal.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    at: Timestamp,
    from: String,
    subject: String,
    query: String,
    run_mode: RunMode,
    confidence: Value,
    reasoning: Value,
    calls: Vec<Call>,
    function_calls: Value,
    elapsed: Elapsed,
    malformed_results: u64,
    outcome: RecordOutcome,
    source: Option<Source>,
}

impl Record {
    /// Build the record. Infallible: a proposal's parts were validated when they were made.
    #[must_use]
    pub fn new(proposal: &Proposal) -> Self {
        let calls = proposal.model.calls().to_vec();
        let outcome = if calls.is_empty() {
            RecordOutcome::NoProposal
        } else {
            RecordOutcome::Calls(calls.iter().map(Call::outcome).collect())
        };
        Self {
            at: proposal.at.clone(),
            from: proposal.message.from().to_owned(),
            subject: proposal.message.subject().to_owned(),
            query: proposal.message.query().to_owned(),
            run_mode: proposal.run_mode,
            confidence: proposal.model.confidence().clone(),
            reasoning: proposal.model.reasoning().clone(),
            calls,
            function_calls: proposal.model.function_calls().clone(),
            elapsed: proposal.elapsed,
            malformed_results: proposal.model.malformed_results(),
            outcome,
            source: proposal.source.clone(),
        }
    }

    /// The event, always [`EVENT`].
    #[must_use]
    pub fn event(&self) -> &'static str {
        EVENT
    }

    /// When the proposal happened.
    #[must_use]
    pub fn at(&self) -> &Timestamp {
        &self.at
    }

    /// The sender.
    #[must_use]
    pub fn from(&self) -> &str {
        &self.from
    }

    /// The subject.
    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// What was asked.
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// The mode that was in force.
    #[must_use]
    pub fn run_mode(&self) -> RunMode {
        self.run_mode
    }

    /// The model's confidence, advisory and opaque.
    #[must_use]
    pub fn confidence(&self) -> &Value {
        &self.confidence
    }

    /// The model's reasoning, advisory and opaque.
    #[must_use]
    pub fn reasoning(&self) -> &Value {
        &self.reasoning
    }

    /// The calls, in the model's order.
    #[must_use]
    pub fn calls(&self) -> &[Call] {
        &self.calls
    }

    /// The function calls the model reported.
    #[must_use]
    pub fn function_calls(&self) -> &Value {
        &self.function_calls
    }

    /// The elapsed time, as measured and rounded.
    #[must_use]
    pub fn elapsed(&self) -> Elapsed {
        self.elapsed
    }

    /// How many entries of the model's `results` were not calls at all.
    #[must_use]
    pub fn malformed_results(&self) -> u64 {
        self.malformed_results
    }

    /// What the proposal amounts to.
    #[must_use]
    pub fn outcome(&self) -> &RecordOutcome {
        &self.outcome
    }

    /// Who produced the record, when the caller said.
    #[must_use]
    pub fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    /// The record as a value: the one document both serialisations are made from.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut fields: Map = Map::new();
        fields.insert("at".to_owned(), Value::from(self.at.as_str()));
        fields.insert(
            "calls".to_owned(),
            Value::Array(self.calls.iter().map(Call::to_value).collect()),
        );
        fields.insert("confidence".to_owned(), self.confidence.clone());
        fields.insert(
            "elapsed_s".to_owned(),
            Value::Decimal(Decimal::new(self.elapsed.as_decimal())),
        );
        fields.insert("event".to_owned(), Value::from(EVENT));
        fields.insert("from".to_owned(), Value::from(self.from.as_str()));
        fields.insert("function_calls".to_owned(), self.function_calls.clone());
        fields.insert(
            "malformed_results".to_owned(),
            Value::from(self.malformed_results),
        );
        fields.insert("outcome".to_owned(), self.outcome.to_value());
        fields.insert("query".to_owned(), Value::from(self.query.as_str()));
        fields.insert("reasoning".to_owned(), self.reasoning.clone());
        fields.insert("run_mode".to_owned(), Value::from(self.run_mode.as_str()));
        if let Some(source) = &self.source {
            fields.insert("source".to_owned(), Value::from(source.as_str()));
        }
        fields.insert("subject".to_owned(), Value::from(self.subject.as_str()));
        Value::Object(fields)
    }

    /// The record as compact JSON, keys sorted: what a log line carries.
    #[must_use]
    pub fn to_json(&self) -> String {
        self.to_value().to_json()
    }

    /// The same record, indented by two spaces: what a caller writes to its result file.
    ///
    /// The values are identical to [`Record::to_json`]; only the whitespace differs, so a file and
    /// a log line cannot disagree about what happened.
    #[must_use]
    pub fn to_json_pretty(&self) -> String {
        self.to_value().to_json_pretty()
    }
}

impl std::fmt::Display for Record {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.to_json())
    }
}
