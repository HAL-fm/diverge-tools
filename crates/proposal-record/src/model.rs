//! What the model answered, as far as a record needs it.

use crate::call::Call;
use crate::refusal::{Code, Refusal};
use crate::value::{Map, Value};

/// The model's answer: its calls, and the three advisory fields.
///
/// The reference reads `result.get("confidence")`, `result.get("reasoning")`,
/// `result.get("results", [])` and `result.get("function_calls")` (`process`, lines 119-130) from a
/// dictionary it was handed. Here the answer is typed, and every way it can be malformed is settled
/// at construction:
///
/// * a missing field and a `null` field are both absent, which the record writes as `null`;
/// * a string `confidence` is carried through unchanged, as is any other value (gotcha 7);
/// * a call that is not an object is counted in [`ModelResult::malformed_results`] and left out of
///   the calls, so "nothing proposed" and "nothing readable" are different records (gotcha 4);
/// * a `results` that is neither absent, `null` nor an array is refused, rather than iterated
///   blindly (gotcha 3);
/// * any other key in the answer is ignored.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelResult {
    calls: Vec<Call>,
    malformed: u64,
    confidence: Value,
    reasoning: Value,
    function_calls: Value,
}

impl ModelResult {
    /// An answer with no calls, no confidence, no reasoning and no function calls: what the
    /// reference records when the model proposes nothing.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            calls: Vec::new(),
            malformed: 0,
            confidence: Value::Null,
            reasoning: Value::Null,
            function_calls: Value::Null,
        }
    }

    /// Read the reference's four keys out of a model answer.
    pub fn from_object(object: &Map) -> Result<Self, Refusal> {
        let entries = match object.get("results") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(entries)) => entries.clone(),
            Some(other) => {
                return Err(Refusal::new(
                    Code::ResultsNotArray,
                    format!("results is {}, not a list of calls", kind_of(other)),
                ));
            }
        };
        let mut calls = Vec::new();
        let mut malformed = 0_u64;
        for entry in entries {
            match entry {
                Value::Object(fields) => calls.push(Call::new(fields)?),
                _ => {
                    malformed = malformed.checked_add(1).ok_or_else(|| {
                        Refusal::new(
                            Code::ResultCountOverflow,
                            "more unreadable results than a count can hold",
                        )
                    })?;
                }
            }
        }
        Ok(Self {
            calls,
            malformed,
            confidence: beside(object, "confidence"),
            reasoning: beside(object, "reasoning"),
            function_calls: beside(object, "function_calls"),
        })
    }

    /// Add one call, keeping the order calls arrive in.
    pub fn with_call(mut self, fields: Map) -> Result<Self, Refusal> {
        self.calls.push(Call::new(fields)?);
        Ok(self)
    }

    /// Set the confidence. It is advisory: nothing in this crate reads it.
    #[must_use]
    pub fn with_confidence(mut self, confidence: Value) -> Self {
        self.confidence = confidence;
        self
    }

    /// Set the reasoning. Advisory, like the confidence.
    #[must_use]
    pub fn with_reasoning(mut self, reasoning: Value) -> Self {
        self.reasoning = reasoning;
        self
    }

    /// Set the function calls the model reported, as they arrived.
    #[must_use]
    pub fn with_function_calls(mut self, function_calls: Value) -> Self {
        self.function_calls = function_calls;
        self
    }

    /// The calls, in the order the model produced them.
    #[must_use]
    pub fn calls(&self) -> &[Call] {
        &self.calls
    }

    /// How many entries of `results` were not objects and were therefore not calls.
    #[must_use]
    pub fn malformed_results(&self) -> u64 {
        self.malformed
    }

    /// The model's confidence, or `null` when it gave none.
    #[must_use]
    pub fn confidence(&self) -> &Value {
        &self.confidence
    }

    /// The model's reasoning, or `null` when it gave none.
    #[must_use]
    pub fn reasoning(&self) -> &Value {
        &self.reasoning
    }

    /// The function calls the model reported, or `null` when it reported none.
    #[must_use]
    pub fn function_calls(&self) -> &Value {
        &self.function_calls
    }

    /// Whether the model proposed nothing at all.
    #[must_use]
    pub fn proposed_nothing(&self) -> bool {
        self.calls.is_empty()
    }
}

impl Default for ModelResult {
    fn default() -> Self {
        Self::empty()
    }
}

/// A field of the answer, with absent and null both read as `null`.
fn beside(object: &Map, name: &str) -> Value {
    object.get(name).cloned().unwrap_or(Value::Null)
}

/// The JSON kind of a value, for a refusal that says what arrived.
fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Integer(_) => "an integer",
        Value::Float(_) => "a number",
        Value::Decimal(_) => "a number",
        Value::Text(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}
