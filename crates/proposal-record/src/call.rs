//! One call the model proposed, and what can be read of its outcome from its own fields.
//!
//! The reference builds four call shapes between the gate and the executor, and the log tells them
//! apart by inspecting the fields in turn (`process`, lines 139-145):
//!
//! ```text
//! echo            {tool, command, mode, executed: false, echo}
//! gate refusal    {tool, command, mode, executed: false, refused}
//! execution       {tool, command, mode, executed: true, rc, ok, stdout, stderr}
//! plan refusal    {tool, executed: false, refused}                     no command
//! ```
//!
//! and two more that are refusals by the same reading:
//!
//! ```text
//! not found       {tool, command, mode, executed: false, refused: "command not found: ..."}
//! timed out       {tool, command, mode, executed: false, refused: "timed out after 120s"}
//! ```
//!
//! A reader of the record should not have to redo that inspection, so [`Call::outcome`] is derived
//! once, from the fields and nothing else, and written into the call beside them (gotcha 2).

use crate::refusal::{Code, Refusal};
use crate::value::{Map, Value};

/// The field the derived outcome is written to. A call that already carries it is refused rather
/// than overwritten.
pub const OUTCOME_FIELD: &str = "outcome";

/// What became of one call, read from the call's own fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CallOutcome {
    /// Nothing was run and a command was rendered: the call is what the mode would have run.
    Echo,
    /// The call ran and its exit code reads as zero.
    Executed,
    /// The call ran and its exit code is non-zero, absent or unreadable: not a success.
    Failed,
    /// The call was withheld, or nothing in it says it was an echo or an execution.
    Refused,
}

impl CallOutcome {
    /// The wire form: `echo`, `executed`, `failed`, `refused`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            CallOutcome::Echo => "echo",
            CallOutcome::Executed => "executed",
            CallOutcome::Failed => "failed",
            CallOutcome::Refused => "refused",
        }
    }

    /// Read a wire form back, for a consumer of a stored record.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "echo" => Some(CallOutcome::Echo),
            "executed" => Some(CallOutcome::Executed),
            "failed" => Some(CallOutcome::Failed),
            "refused" => Some(CallOutcome::Refused),
            _ => None,
        }
    }

    /// Whether the call reached a command runner.
    #[must_use]
    pub fn executed(self) -> bool {
        matches!(self, CallOutcome::Executed | CallOutcome::Failed)
    }
}

impl std::fmt::Display for CallOutcome {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Derive an outcome from a call's fields.
///
/// The order is the whole rule, and refusal is checked first so that no call carrying a refusal can
/// ever be recorded as an execution. Presence decides, not truthiness: a `refused` field that is
/// present and not null is a refusal even when it is an empty string, and an `executed` field that
/// is present and not `true` is not an execution.
///
/// * `refused` present and not null -> [`CallOutcome::Refused`]
/// * `executed` is `true`, `rc` reads as zero -> [`CallOutcome::Executed`]
/// * `executed` is `true`, anything else -> [`CallOutcome::Failed`]
/// * otherwise, `command` or `echo` present and not null -> [`CallOutcome::Echo`]
/// * otherwise -> [`CallOutcome::Refused`]
#[must_use]
pub fn derive_outcome(fields: &Map) -> CallOutcome {
    if is_present(fields, "refused") {
        return CallOutcome::Refused;
    }
    if fields.get("executed").and_then(Value::as_bool) == Some(true) {
        return match fields.get("rc") {
            Some(rc) if rc.reads_as_zero() => CallOutcome::Executed,
            // A non-zero code, a code that is not a number, or no code at all: an execution whose
            // success cannot be read is recorded as a failure, never as a success.
            _ => CallOutcome::Failed,
        };
    }
    if is_present(fields, "command") || is_present(fields, "echo") {
        return CallOutcome::Echo;
    }
    CallOutcome::Refused
}

/// A field is present when it is there and not null.
fn is_present(fields: &Map, name: &str) -> bool {
    fields.get(name).is_some_and(|value| !value.is_null())
}

/// One call: the model's own fields, kept exactly, plus the derived outcome.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    fields: Map,
    outcome: CallOutcome,
}

impl Call {
    /// Build a call from the fields the model produced.
    ///
    /// Refused when the fields already carry [`OUTCOME_FIELD`]: the record would otherwise either
    /// overwrite what the model said or publish two outcomes for one call, and neither is auditable.
    pub fn new(fields: Map) -> Result<Self, Refusal> {
        if fields.contains_key(OUTCOME_FIELD) {
            let named = fields
                .get("tool")
                .and_then(Value::as_str)
                .map(|tool| format!(" for tool {tool:?}"))
                .unwrap_or_default();
            return Err(Refusal::new(
                Code::ReservedCallField,
                format!("a call{named} already carries a {OUTCOME_FIELD:?} field"),
            ));
        }
        let outcome = derive_outcome(&fields);
        Ok(Self { fields, outcome })
    }

    /// The model's fields, without the derived outcome.
    #[must_use]
    pub fn fields(&self) -> &Map {
        &self.fields
    }

    /// What became of the call.
    #[must_use]
    pub fn outcome(&self) -> CallOutcome {
        self.outcome
    }

    /// Any field the model produced, by name.
    ///
    /// The derived outcome is not one of the model's fields; read it with [`Call::outcome`], or read
    /// the published call with [`Call::to_value`], where it sits beside them.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&Value> {
        self.fields.get(name)
    }

    /// The tool the call names, when it names one as text.
    #[must_use]
    pub fn tool(&self) -> Option<&str> {
        self.fields.get("tool").and_then(Value::as_str)
    }

    /// The rendered command, when the call carries one.
    #[must_use]
    pub fn command(&self) -> Option<&str> {
        self.fields.get("command").and_then(Value::as_str)
    }

    /// The refusal text, when the call carries one.
    #[must_use]
    pub fn refused(&self) -> Option<&str> {
        self.fields.get("refused").and_then(Value::as_str)
    }

    /// The `executed` flag, when the call carries one as a boolean.
    #[must_use]
    pub fn executed_flag(&self) -> Option<bool> {
        self.fields.get("executed").and_then(Value::as_bool)
    }

    /// The exit code, when the call carries one.
    #[must_use]
    pub fn rc(&self) -> Option<&Value> {
        self.fields.get("rc")
    }

    /// The call as it is serialised: the model's fields plus the derived outcome.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut fields = self.fields.clone();
        fields.insert(OUTCOME_FIELD.to_owned(), Value::from(self.outcome.as_str()));
        Value::Object(fields)
    }
}
