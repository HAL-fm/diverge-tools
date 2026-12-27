//! Turning a store's answer into entries, without trusting its shape.
//!
//! Two stores answered two shapes. A document store answered flat rows - a key, a question, an
//! answer, a `see` list, a provenance object and a separate dependency map (`broker` L120,
//! `load`) - and a state store answered events whose content was the state-shaped document
//! (`broker` L76, `load`). Both projections live here, so a caller only decodes JSON into
//! [`Row`] or [`StateEvent`] and hands it over.
//!
//! A field the caller could not read as the expected shape is [`Decoded::Unreadable`], never a
//! silent default: that is the difference between "the store sent an empty list" and "the store
//! sent something this crate cannot read", which the reference could not tell apart.

use std::collections::BTreeMap;

use crate::entry::{Corpus, Entry};

/// A field the caller decoded, or could not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Decoded<T> {
    /// The field was not there.
    #[default]
    Absent,
    /// The field was there and had the expected shape.
    Value(T),
    /// The field was there and had a shape this crate cannot read.
    ///
    /// This is where the reference's `TypeError`, `AttributeError` and `ValueError` land: a `see`
    /// value that was neither a list nor JSON text, a provenance value that was neither an object
    /// nor JSON text (`broker` L182, `_json_list`, and L192, `_json_dict`), and a dependency
    /// value that was a string where a list belonged (`broker` L150).
    Unreadable,
}

impl<T> Decoded<T> {
    /// The value, when there was one.
    pub fn into_value(self) -> Option<T> {
        match self {
            Self::Value(value) => Some(value),
            Self::Absent | Self::Unreadable => None,
        }
    }

    /// Whether the field was there and could not be read.
    pub fn is_unreadable(&self) -> bool {
        matches!(self, Self::Unreadable)
    }
}

/// One row of a document store's answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    /// The key the row answers for. A row without one holds nothing (`broker` L131).
    pub key: Option<String>,
    /// The question.
    pub question: Option<String>,
    /// The answer.
    pub answer: Option<String>,
    /// What the entry cites.
    pub see: Decoded<Vec<String>>,
    /// Where the entry came from.
    pub provenance: Decoded<BTreeMap<String, String>>,
    /// The keys this entry points at.
    pub dependencies: Decoded<Vec<String>>,
}

impl Row {
    /// A row for one key.
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            key: Some(key.into()),
            ..Self::default()
        }
    }

    /// The row with a question.
    #[must_use]
    pub fn with_question(mut self, question: impl Into<String>) -> Self {
        self.question = Some(question.into());
        self
    }

    /// The row with an answer.
    #[must_use]
    pub fn with_answer(mut self, answer: impl Into<String>) -> Self {
        self.answer = Some(answer.into());
        self
    }

    /// The row with what the entry cites.
    #[must_use]
    pub fn with_see(mut self, see: Vec<String>) -> Self {
        self.see = Decoded::Value(see);
        self
    }

    /// The row with a `see` field that could not be read.
    #[must_use]
    pub fn with_unreadable_see(mut self) -> Self {
        self.see = Decoded::Unreadable;
        self
    }

    /// The row with provenance.
    #[must_use]
    pub fn with_provenance(mut self, provenance: BTreeMap<String, String>) -> Self {
        self.provenance = Decoded::Value(provenance);
        self
    }

    /// The row with a provenance field that could not be read.
    #[must_use]
    pub fn with_unreadable_provenance(mut self) -> Self {
        self.provenance = Decoded::Unreadable;
        self
    }

    /// The row with the keys it points at.
    #[must_use]
    pub fn with_dependencies(mut self, dependencies: Vec<String>) -> Self {
        self.dependencies = Decoded::Value(dependencies);
        self
    }

    /// The row with a dependency field that could not be read.
    #[must_use]
    pub fn with_unreadable_dependencies(mut self) -> Self {
        self.dependencies = Decoded::Unreadable;
        self
    }
}

/// The error one provider can raise: a stable code and a detail.
///
/// The code stands where the reference put the exception class name in its status line
/// (`broker` L241, `f"{type(exc).__name__}: {exc}"`), so a status line reads the same way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderError {
    code: &'static str,
    detail: String,
}

impl ProviderError {
    /// An error with a stable code and a detail.
    pub fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    /// The stable code.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The detail.
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for ProviderError {}

/// The code a dependency field that is not a list is refused with.
pub const DEPENDENCIES_NOT_A_LIST: &str = "dependencies_not_a_list";

/// The entries one store's rows hold, and why the store failed when it did.
///
/// A row with no key is skipped (`broker` L131). A sibling field that could not be read as its
/// shape contributes nothing, so one unreadable `see` value does not cost the entry
/// (`broker` L182, `_json_list`). A dependency field that could not be read as a list refuses
/// the whole store: the reference iterated a string into single-letter links (`broker` L150,
/// measured: `notalist` became nine links of one character), and a corpus whose edges are that
/// wrong cannot answer a depth walk honestly, so the provider is reported failed instead.
pub fn project_rows(rows: &[Row]) -> Result<Corpus, ProviderError> {
    let mut out = Corpus::new();
    for row in rows {
        let key = row
            .key
            .as_deref()
            .map(str::trim)
            .filter(|key| !key.is_empty());
        let Some(key) = key else {
            continue;
        };
        let links = match &row.dependencies {
            Decoded::Unreadable => {
                return Err(ProviderError::new(
                    DEPENDENCIES_NOT_A_LIST,
                    "a dependency value is not a list",
                ));
            }
            Decoded::Value(links) => links.clone(),
            Decoded::Absent => Vec::new(),
        };
        let see = match row.see.clone() {
            Decoded::Value(see) => see,
            Decoded::Absent | Decoded::Unreadable => Vec::new(),
        };
        let provenance = match row.provenance.clone() {
            Decoded::Value(provenance) => provenance,
            Decoded::Absent | Decoded::Unreadable => BTreeMap::new(),
        };
        let question = match &row.question {
            Some(question) => question.clone(),
            None => String::new(),
        };
        let answer = match &row.answer {
            Some(answer) => answer.clone(),
            None => String::new(),
        };
        out.insert(
            key.to_string(),
            Entry::content(question, answer, links, see, provenance),
        );
    }
    Ok(out)
}

/// One state store's event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateEvent {
    /// The event kind.
    pub kind: String,
    /// The address the event is stored under.
    pub state_key: Option<String>,
    /// The entry the event carries. A cleared event carries none.
    pub content: Option<Entry>,
}

impl StateEvent {
    /// An event of one kind, under one address, carrying one entry.
    pub fn new(kind: impl Into<String>, state_key: Option<String>, content: Option<Entry>) -> Self {
        Self {
            kind: kind.into(),
            state_key,
            content,
        }
    }
}

/// What one state store's events held, and how many were malformed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Projection {
    /// The entries the events held.
    pub entries: Corpus,
    /// How many node events carried an entry but no address.
    pub skipped: usize,
}

/// The entries one state store's events hold, and how many events were malformed.
///
/// An event of another kind is not a corpus event and is ignored, not counted (`broker` L79).
/// A node event whose content is empty is a tombstone, not an entry, and is not counted either
/// (`broker` L84). A node event that carries an entry but no address is malformed: the
/// reference raised `KeyError` out of the provider and lost every good entry beside it
/// (`broker` L86, measured), so it is skipped and counted in [`Projection::skipped`] instead.
pub fn project_events(events: &[StateEvent], node_kind: &str) -> Projection {
    let mut projection = Projection::default();
    for event in events {
        if event.kind != node_kind {
            continue;
        }
        let Some(entry) = event.content.as_ref() else {
            continue;
        };
        if !entry.has_body() {
            continue;
        }
        let key = event
            .state_key
            .as_deref()
            .map(str::trim)
            .filter(|key| !key.is_empty());
        match key {
            Some(key) => {
                projection.entries.insert(key.to_string(), entry.clone());
            }
            None => projection.skipped = projection.skipped.saturating_add(1),
        }
    }
    projection
}
