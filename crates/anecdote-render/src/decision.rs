//! The decision gate's view of one event, as data.
//!
//! The reference read a decision object's attributes with defaults: `evaluated` defaulted to false,
//! `action` to `"none"`, `reason_code` to nothing and `would_be_action` to `"none"`, and the two
//! restart answers out of an untyped mapping. That mapping is why a textual score raised only when
//! the comparisons reached it. Here the same facts are typed, and the two shapes that made the
//! reference raise are values ([`Answer::Text`] and [`Answer::Other`]) so they can be refused with
//! a stable code instead of an exception.

/// One judgement's answer to one question.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Answer<'a> {
    /// The question was not put, or its answer carried no `noul` score. The pattern default stands.
    #[default]
    Absent,
    /// The answer's `noul` score. A score must be finite and in `0.0..=1.0`.
    Noul(f64),
    /// The answer carried a score that is not a number, which the reference compared and raised on.
    Text(&'a str),
    /// The answer was not an object at all, which the reference read an attribute from and raised on.
    Other(&'a str),
}

impl<'a> From<f64> for Answer<'a> {
    fn from(score: f64) -> Answer<'a> {
        Answer::Noul(score)
    }
}

/// What a decision gate decided about one event.
///
/// [`Decision::default`] is a decision that was never evaluated, with `action` `"none"`, no reason
/// code and no answers, which is exactly what the reference saw when it was handed an object with
/// none of those attributes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Decision<'a> {
    /// Whether the gate ran at all. A decision that did not run leaves every pattern default alone.
    pub evaluated: bool,
    /// The fault class the gate resolved, when it resolved one.
    pub fault_class: Option<&'a str>,
    /// The action the gate took. `"none"` is the reference's sentinel for "nothing".
    pub action: Option<&'a str>,
    /// Why the gate answered as it did.
    pub reason_code: Option<&'a str>,
    /// The action the gate would have taken, when it reports one.
    pub would_be_action: Option<&'a str>,
    /// The gate's answer to "would a restart help".
    pub restart_would_help: Answer<'a>,
    /// The gate's answer to "would a restart discard state".
    pub restart_discards_state: Answer<'a>,
}

impl<'a> Decision<'a> {
    /// A decision with nothing decided: not evaluated, no class, no reason, no answers.
    pub fn new() -> Decision<'a> {
        Decision::default()
    }

    /// The action the gate took, with the reference's `"none"` sentinel applied.
    ///
    /// An absent action is the sentinel, which is what the reference's `getattr(..., "none")`
    /// produced. An action that is present and is not `"none"` asks for action.
    pub(crate) fn effective_action(self) -> &'a str {
        self.action.unwrap_or("none")
    }

    /// Does the gate report an action it would have taken?
    ///
    /// The reference treated `"none"`, an absent value and the empty string as "no action"; every
    /// other string is a would-be action and raises `action_required`.
    pub(crate) fn would_have_acted(self) -> bool {
        match self.would_be_action {
            Some(value) => !value.is_empty() && value != "none",
            None => false,
        }
    }
}
