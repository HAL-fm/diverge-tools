//! The retention layer: a declared class, from a vocabulary the caller supplies.
//!
//! A retention class names *why* an artifact is kept. The vocabulary is data: this crate ships none,
//! knows no class name, and has no default registry, so a class that is not in the vocabulary handed
//! in is unregistered and that is the end of it. An unregistered class is invalid even when it is
//! well formed, because a well-formed word for a reason nobody declared is a reason nobody can act
//! on.
//!
//! # Three states, one of which is not a class
//!
//! | the document | what it is | finding? |
//! |---|---|---|
//! | declares no retention value | retained by omission | `retention_absent` |
//! | declares the vocabulary's marker | unclassed, counted, drained by an act | none, listed in [`Report::unclassed`](crate::Report::unclassed) |
//! | declares a class in the vocabulary | classed | none, unless the class is misused |
//!
//! The marker is not a synonym for any class and the vocabulary may not declare it as one: a set
//! that contains its own marker cannot count what is unclassed. That refusal is at load.
//!
//! # Used where it is not permitted
//!
//! A class may be restricted to artifact kinds - a class for personal content has no business on a
//! build log. Three faults follow, and each names the class and the kind:
//!
//! - `retention_not_permitted`: the kind is declared and the class does not admit it;
//! - `retention_kind_absent`: the class is restricted and the document declares no kind, so the
//!   restriction cannot be checked - an unchecked restriction is not a satisfied one;
//! - `retention_marker_not_permitted`: the marker is used on a kind the vocabulary requires to be
//!   classed. This is the direction that matters: "not decided yet" is a safe answer for a record
//!   and the wrong answer for a credential.
//!
//! # The window
//!
//! A class says whether an instance must record the concrete window it is kept for. The instance
//! records it even when it equals the class's own default, so a reader never has to know which
//! version of the vocabulary the producer was reading. A classed document with no window is
//! `retention_window_absent`.

use std::collections::{BTreeMap, BTreeSet};

use crate::Refusal;
use crate::finding::{Code, Finding};
use crate::value::{Document, Value, identifier_problem};

/// Where a document keeps the three values this layer reads.
///
/// The field names are the caller's: this crate knows no key name. All three are read from the top
/// level of the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionFields {
    class: String,
    kind: String,
    window: String,
}

impl RetentionFields {
    /// The three field names.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedVocabulary`] when one of them is not an identifier, or when two of them
    /// are the same field - one field cannot hold both the class and the artifact kind.
    pub fn new(class: &str, kind: &str, window: &str) -> Result<Self, Refusal> {
        let names = [class, kind, window];
        for name in names {
            if let Some(problem) = identifier_problem(name) {
                return Err(Refusal::MalformedVocabulary {
                    found: name.to_owned(),
                    problem,
                });
            }
        }
        let unique: BTreeSet<&str> = names.iter().copied().collect();
        if unique.len() != names.len() {
            return Err(Refusal::MalformedVocabulary {
                found: names.join(", "),
                problem: "two of the three field names are the same field",
            });
        }
        Ok(Self {
            class: class.to_owned(),
            kind: kind.to_owned(),
            window: window.to_owned(),
        })
    }

    /// The field holding the class or the marker.
    #[must_use]
    pub fn class(&self) -> &str {
        &self.class
    }

    /// The field holding the artifact kind.
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// The field holding the window.
    #[must_use]
    pub fn window(&self) -> &str {
        &self.window
    }
}

/// One class in the vocabulary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Class {
    name: String,
    permitted_for: Vec<String>,
    requires_window: bool,
}

impl Class {
    /// A class that may be used on any artifact kind and requires a window.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedClass`] when the name is not an identifier.
    pub fn new(name: &str) -> Result<Self, Refusal> {
        if let Some(problem) = identifier_problem(name) {
            return Err(Refusal::MalformedClass {
                found: name.to_owned(),
                problem,
            });
        }
        Ok(Self {
            name: name.to_owned(),
            permitted_for: Vec::new(),
            requires_window: true,
        })
    }

    /// The same class, permitted on these artifact kinds only.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedClass`] when a kind is not an identifier, or when no kind is given - a
    /// restriction to nothing is a class no document may use, which is not a restriction but an
    /// unusable class.
    pub fn only_for(mut self, kinds: &[&str]) -> Result<Self, Refusal> {
        if kinds.is_empty() {
            return Err(Refusal::MalformedClass {
                found: self.name.clone(),
                problem: "a class restricted to no artifact kind can never be used",
            });
        }
        let mut permitted: Vec<String> = Vec::new();
        for kind in kinds {
            if let Some(problem) = identifier_problem(kind) {
                return Err(Refusal::MalformedClass {
                    found: (*kind).to_owned(),
                    problem,
                });
            }
            if !permitted.iter().any(|held| held == kind) {
                permitted.push((*kind).to_owned());
            }
        }
        self.permitted_for = permitted;
        Ok(self)
    }

    /// The same class, with no window required on the instance.
    #[must_use]
    pub const fn window_not_required(mut self) -> Self {
        self.requires_window = false;
        self
    }

    /// The class's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The artifact kinds it is permitted on, in declaration order, or empty for any kind.
    #[must_use]
    pub fn permitted_for(&self) -> &[String] {
        &self.permitted_for
    }

    /// Whether it is permitted on this artifact kind.
    #[must_use]
    pub fn allows(&self, kind: &str) -> bool {
        self.permitted_for.is_empty() || self.permitted_for.iter().any(|held| held == kind)
    }

    /// Whether the instance must record a window.
    #[must_use]
    pub const fn requires_window(&self) -> bool {
        self.requires_window
    }
}

/// The set of classes a document may name, and the marker that is not one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vocabulary {
    marker: String,
    classes: BTreeMap<String, Class>,
    marker_permitted_for: Vec<String>,
}

impl Vocabulary {
    /// A vocabulary of classes and a marker.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedVocabulary`] when the marker is not an identifier,
    /// [`Refusal::DuplicateClass`] when one name is declared twice, and
    /// [`Refusal::MarkerDeclaredAsClass`] when the marker is also declared as a class.
    pub fn new(marker: &str, classes: Vec<Class>) -> Result<Self, Refusal> {
        if let Some(problem) = identifier_problem(marker) {
            return Err(Refusal::MalformedVocabulary {
                found: marker.to_owned(),
                problem,
            });
        }
        let mut held = BTreeMap::new();
        for class in classes {
            if class.name() == marker {
                return Err(Refusal::MarkerDeclaredAsClass {
                    name: marker.to_owned(),
                });
            }
            if held.contains_key(class.name()) {
                return Err(Refusal::DuplicateClass {
                    name: class.name().to_owned(),
                });
            }
            held.insert(class.name().to_owned(), class);
        }
        Ok(Self {
            marker: marker.to_owned(),
            classes: held,
            marker_permitted_for: Vec::new(),
        })
    }

    /// A vocabulary with no class at all, and only a marker.
    ///
    /// This is the arm for a deployment that has not supplied an authority. Every class a document
    /// declares is then unregistered, and the finding says that no vocabulary was supplied rather
    /// than that the class is unknown: a class that cannot be checked against its authority is not a
    /// classification, and the difference between "unknown word" and "no dictionary" is the
    /// difference between the document's fault and the caller's.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedVocabulary`] when the marker is not an identifier.
    pub fn empty(marker: &str) -> Result<Self, Refusal> {
        Self::new(marker, Vec::new())
    }

    /// The same vocabulary, with the marker permitted on these artifact kinds only.
    ///
    /// A kind outside the list must be classed. The marker stays a marker: this restricts nothing
    /// about which classes are usable.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedVocabulary`] when a kind is not an identifier.
    pub fn marker_only_for(mut self, kinds: &[&str]) -> Result<Self, Refusal> {
        let mut permitted: Vec<String> = Vec::new();
        for kind in kinds {
            if let Some(problem) = identifier_problem(kind) {
                return Err(Refusal::MalformedVocabulary {
                    found: (*kind).to_owned(),
                    problem,
                });
            }
            if !permitted.iter().any(|held| held == kind) {
                permitted.push((*kind).to_owned());
            }
        }
        self.marker_permitted_for = permitted;
        Ok(self)
    }

    /// The marker: the value that means "no class assigned".
    #[must_use]
    pub fn marker(&self) -> &str {
        &self.marker
    }

    /// The class with this name, when the vocabulary declares one.
    #[must_use]
    pub fn class(&self, name: &str) -> Option<&Class> {
        self.classes.get(name)
    }

    /// The declared class names, sorted.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.classes.keys().map(String::as_str).collect()
    }

    /// Whether no class is declared, which is the "no authority supplied" arm.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.classes.is_empty()
    }

    /// Whether the marker may be used on this artifact kind.
    #[must_use]
    fn marker_allows(&self, kind: Option<&str>) -> bool {
        if self.marker_permitted_for.is_empty() {
            return true;
        }
        kind.is_some_and(|kind| self.marker_permitted_for.iter().any(|held| held == kind))
    }
}

/// The retention layer: a field mapping and the vocabulary it is read against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retention {
    fields: RetentionFields,
    vocabulary: Vocabulary,
}

impl Retention {
    /// The layer, reading `fields` and judging against `vocabulary`.
    #[must_use]
    pub const fn new(fields: RetentionFields, vocabulary: Vocabulary) -> Self {
        Self { fields, vocabulary }
    }

    /// The field mapping it reads.
    #[must_use]
    pub const fn fields(&self) -> &RetentionFields {
        &self.fields
    }

    /// The vocabulary it judges against.
    #[must_use]
    pub const fn vocabulary(&self) -> &Vocabulary {
        &self.vocabulary
    }

    /// Judge one document's retention, appending findings and the unclassed state.
    pub(crate) fn check(
        &self,
        document: &Document,
        out: &mut Vec<Finding>,
        unclassed: &mut Vec<String>,
    ) {
        let artifact = document.id();
        let body = document.body();
        let class_field = self.fields.class();
        let declared = body
            .get(class_field)
            .and_then(Value::as_text)
            .filter(|text| !text.is_empty());

        let Some(declared) = declared else {
            out.push(Finding::new(
                artifact,
                class_field,
                Code::RetentionAbsent,
                format!(
                    "declares no {class_field}, so nothing says why this artifact is kept; write a class from the vocabulary or the unclassed marker"
                ),
                vec![class_field.to_owned()],
            ));
            return;
        };

        if declared == self.vocabulary.marker() {
            let kind = body
                .get(self.fields.kind())
                .and_then(Value::as_text)
                .filter(|text| !text.is_empty());
            if !self.vocabulary.marker_allows(kind) {
                out.push(Finding::new(
                    artifact,
                    class_field,
                    Code::RetentionMarkerNotPermitted,
                    format!(
                        "{} is the unclassed marker and this artifact's kind ({}) must be classed; a holding area is not a retention decision",
                        Value::text(self.vocabulary.marker()).describe(),
                        kind.map_or("none is declared", |held| held)
                    ),
                    vec![class_field.to_owned(), self.fields.kind().to_owned()],
                ));
            }
            unclassed.push(artifact.to_owned());
            return;
        }

        let Some(class) = self.vocabulary.class(declared) else {
            let detail = if self.vocabulary.is_empty() {
                format!(
                    "{} is a class, but no class vocabulary was supplied, so it cannot be checked against its authority",
                    Value::text(declared).describe()
                )
            } else {
                format!(
                    "{} is not registered; registered: {}",
                    Value::text(declared).describe(),
                    self.vocabulary.names().join(", ")
                )
            };
            out.push(Finding::new(
                artifact,
                class_field,
                Code::RetentionUnregistered,
                detail,
                vec![class_field.to_owned()],
            ));
            return;
        };

        if class.requires_window() {
            let window = body
                .get(self.fields.window())
                .and_then(Value::as_text)
                .filter(|text| !text.is_empty());
            if window.is_none() {
                out.push(Finding::new(
                    artifact,
                    self.fields.window(),
                    Code::RetentionWindowAbsent,
                    format!(
                        "is classed as {} but records no {}, so how long it is kept is inferred from the vocabulary rather than stated by the artifact",
                        Value::text(declared).describe(),
                        self.fields.window()
                    ),
                    vec![class_field.to_owned(), self.fields.window().to_owned()],
                ));
            }
        }

        if !class.permitted_for().is_empty() {
            let kind = body
                .get(self.fields.kind())
                .and_then(Value::as_text)
                .filter(|text| !text.is_empty());
            match kind {
                None => out.push(Finding::new(
                    artifact,
                    self.fields.kind(),
                    Code::RetentionKindAbsent,
                    format!(
                        "{} is permitted only on certain artifact kinds, and this document declares no {}, so the restriction cannot be checked",
                        Value::text(declared).describe(),
                        self.fields.kind()
                    ),
                    vec![class_field.to_owned(), self.fields.kind().to_owned()],
                )),
                Some(kind) if !class.allows(kind) => out.push(Finding::new(
                    artifact,
                    self.fields.kind(),
                    Code::RetentionNotPermitted,
                    format!(
                        "{} is not permitted on artifact kind {}, which this class admits: {}",
                        Value::text(declared).describe(),
                        Value::text(kind).describe(),
                        class.permitted_for().join(", ")
                    ),
                    vec![class_field.to_owned(), self.fields.kind().to_owned()],
                )),
                Some(_) => {}
            }
        }
    }
}
