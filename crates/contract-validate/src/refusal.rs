//! Why a rule set was refused before it ever judged a document.
//!
//! A refusal is a load-time outcome, not a finding: nothing was checked, so no finding exists. The
//! distinction matters because the two have different fixes. A finding says a document is wrong. A
//! refusal says the *rules* are, and until they are fixed every document is unjudged.
//!
//! The load path is where this crate keeps its promise that a rule never silently does not fire. A
//! kind word it does not implement - `$ref`, `allOf`, `oneOf`, `pattern`, `format`, anything outside
//! the listed vocabulary - is refused here, with the word quoted back. It is never accepted and
//! then ignored, because a schema that accepts `pattern` and does not apply it is worse than one
//! that has no patterns: the first reads green.

use std::fmt;

/// Why a rule set, a document or a pin was refused.
///
/// Every variant carries a stable [`code`](Self::code) and a [`rank`](Self::rank). When one input has
/// several faults, [`least`](Self::least) reports the lowest rank, and a tie is broken by the
/// rendered refusal, so which fault is reported never depends on the order the caller built its
/// rules in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A document identifier, or its body, was not usable.
    MalformedDocument {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A declared field name was not an identifier.
    MalformedField {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// One spec declared the same field twice.
    DuplicateField {
        /// The field, as declared.
        field: String,
    },
    /// A spec declared no field at all.
    EmptySpec,
    /// A closed set declared no member.
    EmptySet,
    /// A type word is outside the vocabulary this crate implements.
    UnknownFieldType {
        /// What arrived.
        found: String,
    },
    /// A type word names a shape that needs an operand `parse` cannot supply.
    FieldTypeNeedsOperand {
        /// What arrived.
        found: String,
    },
    /// A relation's operands do not describe a relation.
    MalformedRule {
        /// What arrived, rendered.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A relation kind is outside the vocabulary this crate implements.
    UnknownRuleKind {
        /// What arrived.
        found: String,
    },
    /// A pin's name was not usable.
    MalformedPin {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// One pin set names an artifact twice.
    DuplicatePin {
        /// The name pinned twice.
        name: String,
    },
    /// One pin set carries two active pins for one artifact.
    DuplicateActivePin {
        /// The name with two active pins.
        name: String,
    },
    /// A pinned digest is not a digest this crate can compare.
    MalformedDigest {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A retention class name was not usable.
    MalformedClass {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// One vocabulary declares a class twice.
    DuplicateClass {
        /// The class declared twice.
        name: String,
    },
    /// A vocabulary declares its marker as a class.
    MarkerDeclaredAsClass {
        /// The name that is both.
        name: String,
    },
    /// A retention vocabulary, or the field mapping that reads it, was not usable.
    MalformedVocabulary {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MalformedDocument { .. } => "malformed_document",
            Self::MalformedField { .. } => "malformed_field",
            Self::DuplicateField { .. } => "duplicate_field",
            Self::EmptySpec => "empty_spec",
            Self::EmptySet => "empty_set",
            Self::UnknownFieldType { .. } => "unknown_field_type",
            Self::FieldTypeNeedsOperand { .. } => "field_type_needs_operand",
            Self::MalformedRule { .. } => "malformed_rule",
            Self::UnknownRuleKind { .. } => "unknown_rule_kind",
            Self::MalformedPin { .. } => "malformed_pin",
            Self::DuplicatePin { .. } => "duplicate_pin",
            Self::DuplicateActivePin { .. } => "duplicate_active_pin",
            Self::MalformedDigest { .. } => "malformed_digest",
            Self::MalformedClass { .. } => "malformed_class",
            Self::DuplicateClass { .. } => "duplicate_class",
            Self::MarkerDeclaredAsClass { .. } => "marker_declared_as_class",
            Self::MalformedVocabulary { .. } => "malformed_vocabulary",
        }
    }

    /// Its place in the selection order: a lower rank is reported first when several are present.
    #[must_use]
    pub const fn rank(&self) -> u8 {
        match self {
            Self::MalformedDocument { .. } => 0,
            Self::MalformedField { .. } => 1,
            Self::DuplicateField { .. } => 2,
            Self::EmptySpec => 3,
            Self::EmptySet => 4,
            Self::UnknownFieldType { .. } => 5,
            Self::FieldTypeNeedsOperand { .. } => 6,
            Self::MalformedRule { .. } => 7,
            Self::UnknownRuleKind { .. } => 8,
            Self::MalformedPin { .. } => 9,
            Self::DuplicatePin { .. } => 10,
            Self::DuplicateActivePin { .. } => 11,
            Self::MalformedDigest { .. } => 12,
            Self::MalformedClass { .. } => 13,
            Self::DuplicateClass { .. } => 14,
            Self::MarkerDeclaredAsClass { .. } => 15,
            Self::MalformedVocabulary { .. } => 16,
        }
    }

    /// The one fault to report out of several: the lowest rank, then the least rendering.
    ///
    /// Reporting the first fault encountered instead would make the answer depend on the order the
    /// caller listed its rules in, which is the same non-determinism the findings are sorted to
    /// avoid. The rendering is the tie-break because it is content, and content is the only thing
    /// allowed to decide.
    #[must_use]
    pub fn least(faults: Vec<Self>) -> Option<Self> {
        faults.into_iter().min_by(|left, right| {
            left.rank()
                .cmp(&right.rank())
                .then_with(|| left.to_string().cmp(&right.to_string()))
        })
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedDocument { found, problem } => {
                write!(f, "document {found:?} is not declarable: {problem}")
            }
            Self::MalformedField { found, problem } => {
                write!(f, "field name {found:?} is not an identifier: {problem}")
            }
            Self::DuplicateField { field } => {
                write!(f, "one spec declares field {field:?} twice")
            }
            Self::EmptySpec => write!(
                f,
                "a spec declares no field, so no document can meet it and every document would pass it"
            ),
            Self::EmptySet => write!(
                f,
                "a closed set declares no member, so no value can be in it and the field admits nothing"
            ),
            Self::UnknownFieldType { found } => write!(
                f,
                "type {found:?} is not a type this crate implements; a type it cannot check is refused, never accepted and ignored"
            ),
            Self::FieldTypeNeedsOperand { found } => write!(
                f,
                "type {found:?} names a shape that needs its members or its nested spec, which a bare word cannot carry"
            ),
            Self::MalformedRule { found, problem } => {
                write!(f, "relation {found} is not a relation: {problem}")
            }
            Self::UnknownRuleKind { found } => write!(
                f,
                "rule kind {found:?} is not a relation this crate implements; an unrecognised kind is refused at load, never a rule that silently does not fire"
            ),
            Self::MalformedPin { found, problem } => {
                write!(f, "pin name {found:?} is not usable: {problem}")
            }
            Self::DuplicatePin { name } => {
                write!(
                    f,
                    "pin set names {name:?} twice, so which digest is pinned is ambiguous"
                )
            }
            Self::DuplicateActivePin { name } => write!(
                f,
                "pin set carries two active pins for {name:?}; a superseded pin is history, a second active one is a contradiction"
            ),
            Self::MalformedDigest { found, problem } => write!(
                f,
                "pinned digest {found:?} is not a digest this crate can compare: {problem}"
            ),
            Self::MalformedClass { found, problem } => {
                write!(f, "retention class {found:?} is not usable: {problem}")
            }
            Self::DuplicateClass { name } => {
                write!(f, "one vocabulary declares class {name:?} twice")
            }
            Self::MarkerDeclaredAsClass { name } => write!(
                f,
                "{name:?} is the vocabulary's marker and a class in the same vocabulary; a marker is not a class, and a set that contains it cannot count unclassed artifacts"
            ),
            Self::MalformedVocabulary { found, problem } => {
                write!(f, "retention vocabulary {found:?} is not usable: {problem}")
            }
        }
    }
}

impl std::error::Error for Refusal {}
