//! One record of one outcome: what it was, why it landed here, and which attempt it is.
//!
//! A record is append-only. Nothing in this crate rewrites one: a later attempt is a new record
//! whose [`linked_id`](DeadLetter::linked_id) names the original, and the original keeps exactly the
//! bytes it was written with. That is the difference between a queue an operator can audit and a
//! table where the last writer decides what happened.
//!
//! # The fields are the whole of what a notice may say
//!
//! A record carries a map of named fields - a target, a customer note, an internal trace id - and
//! nothing here decides which of them a person may see. [`DeadLetter::notice`] takes an
//! [`AllowList`](crate::AllowList) and copies across only the names on it, so the internal trace id
//! stays internal because nobody listed it, not because somebody remembered to remove it.

use std::collections::BTreeMap;

use crate::notice::{AllowList, NoticeBody};
use crate::time;
use crate::{Refusal, check_name, check_token, require};

/// What became of an attempt.
///
/// Two states and no third. A record either reports a failure - it landed, with the reason it could
/// not be completed - or it is the request for another attempt, which is what a requeue appends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    /// The attempt could not be completed, so the outcome is sitting in the queue.
    Landed,
    /// Another attempt was asked for, so this record is the request rather than a failure.
    Requeued,
}

impl State {
    /// A stable code for this state.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Landed => "landed",
            Self::Requeued => "requeued",
        }
    }
}

impl std::fmt::Display for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

/// Why an outcome landed here.
///
/// A coded reason, not a sentence: `upstream_timeout` is something a routing table and a metric can
/// be written against, and the optional detail carries the sentence a person needs. The code is a
/// name and is checked like one; the detail is free text and is exactly the sort of thing a notice
/// must not carry unless somebody allow-lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason {
    code: String,
    detail: Option<String>,
}

impl Reason {
    /// A reason with no detail.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] when the code is empty, or [`Refusal::InvalidName`] when it is not a
    /// lowercase slug.
    pub fn new(code: impl Into<String>) -> Result<Self, Refusal> {
        let code = code.into();
        check_name("reason code", &code)?;
        Ok(Self { code, detail: None })
    }

    /// A reason with detail.
    ///
    /// # Errors
    ///
    /// As [`Reason::new`], plus [`Refusal::EmptyField`] when the detail is empty or whitespace only:
    /// a detail that says nothing is not a detail.
    pub fn detailed(code: impl Into<String>, detail: impl Into<String>) -> Result<Self, Refusal> {
        let mut reason = Self::new(code)?;
        let detail = detail.into();
        require("reason.detail", &detail)?;
        reason.detail = Some(detail);
        Ok(reason)
    }

    /// The coded reason.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The detail, when the caller supplied one.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }
}

impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.detail {
            Some(detail) => write!(f, "{}: {detail}", self.code),
            None => f.write_str(&self.code),
        }
    }
}

/// One record of one outcome.
///
/// Built with [`DeadLetter::landed`] and appended with
/// [`DeadLetters::land`](crate::DeadLetters::land). A retry is built by the store and only by the
/// store, because the shape of a retry - a new identifier, a link to the original, the next attempt
/// number - is the rule this crate exists to keep in one place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeadLetter {
    id: String,
    outcome: String,
    linked_id: Option<String>,
    attempt: u32,
    state: State,
    reason: Reason,
    landed_at: String,
    fields: BTreeMap<String, String>,
}

impl DeadLetter {
    /// The original record of an outcome: no link, attempt 1, state [`State::Landed`].
    ///
    /// The identifier and the outcome are separate on purpose. The identifier names this record and
    /// is what a retry links to; the outcome names the work that could not be completed and is what
    /// the one disposition is keyed by. A record whose identifier is its outcome is allowed - the
    /// common case, and what the example in the crate documentation does - but it is not required.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] or [`Refusal::InvalidToken`] for an identifier that is empty, carries
    /// whitespace or a control character, or is longer than
    /// [`IDENTIFIER_MAX_BYTES`](crate::IDENTIFIER_MAX_BYTES); [`Refusal::InvalidTimestamp`] for a
    /// malformed instant; [`Refusal::InvalidName`] for a field name that is not a lowercase slug;
    /// [`Refusal::EmptyField`] for a field with no value; [`Refusal::DuplicateField`] for a name
    /// listed twice.
    pub fn landed<K, V>(
        id: impl Into<String>,
        outcome: impl Into<String>,
        reason: Reason,
        landed_at: impl Into<String>,
        fields: impl IntoIterator<Item = (K, V)>,
    ) -> Result<Self, Refusal>
    where
        K: Into<String>,
        V: Into<String>,
    {
        let id = id.into();
        let outcome = outcome.into();
        let landed_at = landed_at.into();
        check_token("id", &id)?;
        check_token("outcome", &outcome)?;
        time::check("landed_at", &landed_at)?;
        let mut held: BTreeMap<String, String> = BTreeMap::new();
        for (name, value) in fields {
            let (name, value) = (name.into(), value.into());
            check_name("field name", &name)?;
            if value.trim().is_empty() {
                return Err(Refusal::EmptyField(format!("fields.{name}")));
            }
            if held.insert(name.clone(), value).is_some() {
                return Err(Refusal::DuplicateField(name));
            }
        }
        Ok(Self {
            id,
            outcome,
            linked_id: None,
            attempt: 1,
            state: State::Landed,
            reason,
            landed_at,
            fields: held,
        })
    }

    /// The retry of an outcome: a new identifier, a link to the original, the next attempt number.
    ///
    /// Crate-private because it is the whole linking rule: the caller cannot choose to link a retry
    /// to its sibling, and cannot number an attempt by hand. The reason and the fields are inherited
    /// from the original, because the outcome did not change - only the attempt did.
    ///
    /// # Errors
    ///
    /// [`Refusal::InvalidTimestamp`] when the instant is malformed, or [`Refusal::InvalidToken`] when
    /// the derived identifier does not fit the identifier bound.
    pub(crate) fn retry(
        original: &Self,
        attempt: u32,
        at: impl Into<String>,
    ) -> Result<Self, Refusal> {
        let at = at.into();
        time::check("requeued_at", &at)?;
        let id = format!("{}#{attempt}", original.id);
        check_token("id", &id)?;
        Ok(Self {
            id,
            outcome: original.outcome.clone(),
            linked_id: Some(original.id.clone()),
            attempt,
            state: State::Requeued,
            reason: original.reason.clone(),
            landed_at: at,
            fields: original.fields.clone(),
        })
    }

    /// This record's identifier.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The outcome this record belongs to: the key the one disposition is stored under.
    #[must_use]
    pub fn outcome(&self) -> &str {
        &self.outcome
    }

    /// The identifier of the original record, when this one is a retry.
    ///
    /// Every retry names the **original** of its chain, never the record it was requeued from, so
    /// one hop is enough to read a whole chain out of the queue.
    #[must_use]
    pub fn linked_id(&self) -> Option<&str> {
        self.linked_id.as_deref()
    }

    /// The identifier of the original of this chain: this record's own id when it is the original.
    #[must_use]
    pub fn root_id(&self) -> &str {
        self.linked_id.as_deref().unwrap_or(&self.id)
    }

    /// Which attempt this record is, counting the original as 1.
    #[must_use]
    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    /// What became of this attempt.
    #[must_use]
    pub fn state(&self) -> State {
        self.state
    }

    /// Why it landed here.
    #[must_use]
    pub fn reason(&self) -> &Reason {
        &self.reason
    }

    /// When it landed, or when the requeue was asked for, as text.
    #[must_use]
    pub fn landed_at(&self) -> &str {
        &self.landed_at
    }

    /// Every field, in name order.
    #[must_use]
    pub fn fields(&self) -> &BTreeMap<String, String> {
        &self.fields
    }

    /// One field's value, if the record carries that name.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(String::as_str)
    }

    /// The message a person is shown, built only from allow-listed fields.
    ///
    /// This is the only way to build a [`NoticeBody`], and it copies a field across only when the
    /// allow list names it. A field that is not on the list is never read, so it cannot reach a
    /// notice by being overlooked: the same record with the same fields and a shorter allow list
    /// produces a shorter notice, and the difference is the whole of what a caller decided to say.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyNotice`] when the record carries none of the allow-listed fields: a notice
    /// with nothing in it is a message that looks like an answer and is not one.
    pub fn notice(&self, allow: &AllowList) -> Result<NoticeBody, Refusal> {
        NoticeBody::build(self, allow)
    }
}

#[cfg(test)]
mod tests {
    use super::{DeadLetter, Reason, State};
    use crate::Refusal;

    fn reason() -> Reason {
        Reason::new("upstream_timeout").expect("a coded reason")
    }

    #[test]
    fn a_derived_retry_identifier_that_does_not_fit_the_bound_is_refused() {
        // Not reachable through the public surface for a realistic identifier, because the original
        // would have to be written at the identifier bound already. The path exists so that the
        // bound is enforced on a derived identifier too, and a refusal that has never been run is a
        // refusal nobody has checked.
        let longest = "a".repeat(crate::IDENTIFIER_MAX_BYTES);
        let original = DeadLetter::landed(
            longest,
            "out-1",
            reason(),
            "2026-12-26T10:00:00Z",
            [("target", "payments")],
        )
        .expect("a record at the bound");
        let retried: Result<_, Refusal> = DeadLetter::retry(&original, 2, "2026-12-26T11:00:00Z");
        assert_eq!(
            retried.expect_err("the derived id is longer").code(),
            "invalid_token"
        );
    }

    #[test]
    fn the_original_is_attempt_one_and_names_no_link() {
        let record = DeadLetter::landed(
            "out-1",
            "work-7",
            reason(),
            "2026-12-26T10:00:00Z",
            [("target", "payments")],
        )
        .expect("a record");
        assert_eq!(record.attempt(), 1);
        assert_eq!(record.state(), State::Landed);
        assert_eq!(record.linked_id(), None);
        assert_eq!(record.root_id(), "out-1");
        assert_eq!(record.outcome(), "work-7");
    }
}
