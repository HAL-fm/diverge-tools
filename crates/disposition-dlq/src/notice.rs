//! The message a person is shown, built only from fields somebody allow-listed.
//!
//! Redaction by removal is a promise that has to be kept on every path that writes a message, and it
//! is broken by the path nobody remembered. This module inverts it: a [`NoticeBody`] is built by
//! copying the allow-listed names across and nothing else, so a field nobody listed is never read.
//! The record can carry an internal trace id, a stack fragment and an upstream body; none of them
//! can reach a notice without a line of configuration that says so, and that line is reviewable.
//!
//! # The allow list is ordered and is the notice's order
//!
//! A message a person reads has a shape: what happened, then what they can do, then the reference
//! they quote back. [`AllowList`] holds the names in the order the caller declared, and a notice
//! follows it, so the order is a decision somebody made rather than the alphabetical accident of a
//! map. A name listed twice is refused: one field, one place in a notice.
//!
//! # Empty is refused, twice
//!
//! An allow list that names no field can never build a notice, and is refused when it is made. A
//! record that carries none of the allow-listed names would produce a notice with no lines, and is
//! refused when the notice is built. In both cases the alternative is a message that renders as an
//! answer - a heading with nothing under it, or an empty string in a mail body - which a reader
//! takes as "there is nothing to say" when the truth is "nobody said it".

use std::fmt;

use crate::record::DeadLetter;
use crate::{Refusal, check_name};

/// The fields a notice may be built from, in the order the notice shows them.
///
/// There is no default and no builder that supplies one. Which fields a person may see is a
/// decision about a deployment's own data, and a library that guessed it would be guessing about
/// somebody else's customers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowList {
    names: Vec<String>,
}

impl AllowList {
    /// An allow list naming fields in the order a notice shows them.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyAllowance`] when no name is given, [`Refusal::InvalidName`] when a name is not
    /// a lowercase slug of at most [`NAME_MAX_BYTES`] bytes, or [`Refusal::DuplicateAllowance`] when
    /// a name is listed twice.
    pub fn new(names: impl IntoIterator<Item = impl Into<String>>) -> Result<Self, Refusal> {
        let mut held: Vec<String> = Vec::new();
        for name in names {
            let name = name.into();
            check_name("field name", &name)?;
            if held.contains(&name) {
                return Err(Refusal::DuplicateAllowance(name));
            }
            held.push(name);
        }
        if held.is_empty() {
            return Err(Refusal::EmptyAllowance);
        }
        Ok(Self { names: held })
    }

    /// The names, in the order a notice shows them.
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Whether a field may reach a notice.
    #[must_use]
    pub fn accepts(&self, name: &str) -> bool {
        self.names.iter().any(|allowed| allowed == name)
    }

    /// How many fields the notice may carry.
    #[must_use]
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Whether the list allows nothing at all.
    ///
    /// Always `false` for a list this crate built, because [`AllowList::new`] refuses an empty one.
    /// It exists so the pair is complete for a caller reading a length.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

/// One line of a notice: an allow-listed field name and its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeLine {
    name: String,
    value: String,
}

impl NoticeLine {
    /// The field name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The value the record carried.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }
}

impl fmt::Display for NoticeLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name, self.value)
    }
}

/// The message a person is shown.
///
/// Built by [`DeadLetter::notice`] and by nothing else: the fields are private and the only
/// constructor is crate-private, so there is no path from a record to a notice that does not pass
/// through an [`AllowList`]. That is what makes "internal detail stays out" a property of the type
/// rather than a habit of its callers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeBody {
    lines: Vec<NoticeLine>,
}

impl NoticeBody {
    /// Copy the allow-listed fields across, in the allow list's order.
    pub(crate) fn build(record: &DeadLetter, allow: &AllowList) -> Result<Self, Refusal> {
        let mut lines = Vec::with_capacity(allow.len());
        for name in allow.names() {
            if let Some(value) = record.field(name) {
                lines.push(NoticeLine {
                    name: name.clone(),
                    value: value.to_owned(),
                });
            }
        }
        if lines.is_empty() {
            return Err(Refusal::EmptyNotice);
        }
        Ok(Self { lines })
    }

    /// The lines, in the order the allow list declared them.
    #[must_use]
    pub fn lines(&self) -> &[NoticeLine] {
        &self.lines
    }

    /// One line by field name, if the notice carries it.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&NoticeLine> {
        self.lines.iter().find(|line| line.name == name)
    }

    /// The notice as text: one `name: value` line each, newline separated.
    ///
    /// A rendering, not a serialisation. Anything that a signature covers needs the canonical form
    /// this crate does not own, so nothing here claims to be bytes somebody can sign.
    #[must_use]
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<String>>()
            .join("\n")
    }
}
