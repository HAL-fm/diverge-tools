//! The structural layer: a typed spec, not a schema engine.
//!
//! A [`Spec`] says which fields an object declares, which of them are required, what type each one
//! is, and what to do with a field it does not declare. It is a closed tree of six shapes. There is
//! no `$ref`, no `allOf`, no `pattern`, no `format` and no regex anywhere in this crate, and every
//! one of those words is a refusal at load rather than a rule that quietly does nothing - see the
//! crate docs for the scope boundary and why it is drawn here.
//!
//! # What is checked
//!
//! | declared type | meets it | does not |
//! |---|---|---|
//! | `text` | one string of at least one character | empty text, any other shape |
//! | `text-list` | a list whose every element is such text | a list with one empty or non-text element |
//! | `integer` | a signed 64-bit integer | text that looks like a number, a boolean |
//! | `boolean` | `true` or `false` | text `"true"` |
//! | `closed-set` | one of the declared strings | a string outside the set |
//! | `object` | an object meeting the nested spec | any other shape |
//! | `object-list` | a list whose every element meets the nested spec | a list with one element that does not |
//!
//! An absent optional field is simply absent: it is not defaulted, and no rule reads a default,
//! because a default is a value nobody declared. An explicit null meets no declared type - it is
//! present, so it is not absent, and it is nothing, so it is not a value: it is `wrong_type` with
//! the found shape named `null`.
//!
//! An empty text is refused for `text` on purpose. A required field written with nothing in it has
//! satisfied presence without declaring anything, which is the shape of fault a required field
//! exists to prevent.

use std::collections::BTreeSet;

use crate::Refusal;
use crate::finding::{Code, Finding, root_or};
use crate::value::{Value, child, identifier_problem, indexed};

/// What a spec does with a key it does not declare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownPolicy {
    /// A field the spec does not declare is a finding.
    ///
    /// The default, and the only setting under which the spec describes the object. A field
    /// nothing checks is a field that is advisory.
    Refuse,
    /// A field the spec does not declare is carried and not judged.
    ///
    /// Declared permissiveness, chosen by the caller for an object that is deliberately open. It is
    /// a policy and not an oversight: the tightening of this policy from `Ignore` to `Refuse` is a
    /// breaking change, and [`crate::backward_compatibility`] reports it as one.
    Ignore,
}

impl UnknownPolicy {
    /// The word a caller declares it with.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Refuse => "refuse",
            Self::Ignore => "ignore",
        }
    }
}

/// A type a declared field may carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldType {
    /// One non-empty string.
    Text,
    /// A list of non-empty strings. An empty list is a declaration of none, and is permitted.
    TextList,
    /// A signed 64-bit integer.
    Integer,
    /// `true` or `false`.
    Boolean,
    /// One of a declared set of strings.
    ClosedTextSet(BTreeSet<String>),
    /// An object meeting a nested spec.
    Object(Spec),
    /// A list whose every element meets a nested spec.
    ObjectList(Spec),
}

impl FieldType {
    /// Every type word this crate implements, in the order the docs list them.
    ///
    /// A word outside this list is [`Refusal::UnknownFieldType`]. The list is the whole vocabulary:
    /// there is nothing else to fall back to.
    pub const WORDS: [&'static str; 7] = [
        "text",
        "text-list",
        "integer",
        "boolean",
        "closed-set",
        "object",
        "object-list",
    ];

    /// The word this crate calls the type.
    #[must_use]
    pub const fn word(&self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::TextList => "text-list",
            Self::Integer => "integer",
            Self::Boolean => "boolean",
            Self::ClosedTextSet(_) => "closed-set",
            Self::Object(_) => "object",
            Self::ObjectList(_) => "object-list",
        }
    }

    /// Read a bare type word.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownFieldType`] for a word outside [`WORDS`](Self::WORDS) - which includes the
    /// schema-engine words this crate deliberately does not implement (`$ref`, `allOf`, `anyOf`,
    /// `oneOf`, `not`, `if`, `pattern`, `format`, `minimum`, `maxLength`, `uniqueItems`, `const`) -
    /// and [`Refusal::FieldTypeNeedsOperand`] for `closed-set`, `object` and `object-list`, whose
    /// members or nested spec a bare word cannot carry. Accepting either and then not applying it
    /// is exactly the failure this refusal prevents.
    pub fn parse(word: &str) -> Result<Self, Refusal> {
        match word {
            "text" => Ok(Self::Text),
            "text-list" => Ok(Self::TextList),
            "integer" => Ok(Self::Integer),
            "boolean" => Ok(Self::Boolean),
            "closed-set" | "object" | "object-list" => Err(Refusal::FieldTypeNeedsOperand {
                found: word.to_owned(),
            }),
            _ => Err(Refusal::UnknownFieldType {
                found: word.to_owned(),
            }),
        }
    }

    /// A closed set of strings.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedField`] when a member is empty or not printable ASCII, and
    /// [`Refusal::EmptySet`] when there is no member at all: a set that admits nothing is not what a
    /// declaration of a closed set says, and it would refuse every document while reading as a set.
    pub fn closed_set<S: Into<String>>(
        members: impl IntoIterator<Item = S>,
    ) -> Result<Self, Refusal> {
        let mut set = BTreeSet::new();
        for member in members {
            let member = member.into();
            if let Some(problem) = set_member_problem(&member) {
                return Err(Refusal::MalformedField {
                    found: member,
                    problem,
                });
            }
            set.insert(member);
        }
        if set.is_empty() {
            return Err(Refusal::EmptySet);
        }
        Ok(Self::ClosedTextSet(set))
    }

    /// An object meeting a nested spec.
    #[must_use]
    pub const fn object(spec: Spec) -> Self {
        Self::Object(spec)
    }

    /// A list whose every element meets a nested spec.
    #[must_use]
    pub const fn object_list(spec: Spec) -> Self {
        Self::ObjectList(spec)
    }
}

/// What is wrong with a member of a closed set, or `None` when it is usable.
///
/// A member is compared to text in a document character for character, so it must be non-empty
/// printable ASCII: a member carrying a non-ASCII character would compare against a document this
/// crate cannot spell in its own source.
fn set_member_problem(member: &str) -> Option<&'static str> {
    if member.is_empty() {
        return Some("a closed set member is empty");
    }
    if !member.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Some("a closed set member is not printable ASCII");
    }
    None
}

/// One field a spec declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    name: String,
    required: bool,
    field_type: FieldType,
}

impl Field {
    /// A field that must be declared.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedField`] when the name is not an identifier.
    pub fn required(name: &str, field_type: FieldType) -> Result<Self, Refusal> {
        Self::new(name, field_type, true)
    }

    /// A field that may be absent.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedField`] when the name is not an identifier.
    pub fn optional(name: &str, field_type: FieldType) -> Result<Self, Refusal> {
        Self::new(name, field_type, false)
    }

    /// Both constructors, in one place.
    fn new(name: &str, field_type: FieldType, required: bool) -> Result<Self, Refusal> {
        if let Some(problem) = identifier_problem(name) {
            return Err(Refusal::MalformedField {
                found: name.to_owned(),
                problem,
            });
        }
        Ok(Self {
            name: name.to_owned(),
            required,
            field_type,
        })
    }

    /// The key this field declares.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether a document must declare it.
    #[must_use]
    pub const fn is_required(&self) -> bool {
        self.required
    }

    /// The type it declares.
    #[must_use]
    pub const fn field_type(&self) -> &FieldType {
        &self.field_type
    }
}

/// A closed tree of declared fields: what an object must carry, and what it may.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    fields: Vec<Field>,
    unknown: UnknownPolicy,
}

impl Spec {
    /// A spec that refuses undeclared fields.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptySpec`] when no field is declared - a spec that constrains nothing would pass
    /// every document, which is indistinguishable from not checking it - and
    /// [`Refusal::DuplicateField`] when one name is declared twice, because two declarations of one
    /// field make the applicable type depend on which came first.
    pub fn new(fields: Vec<Field>) -> Result<Self, Refusal> {
        if fields.is_empty() {
            return Err(Refusal::EmptySpec);
        }
        let mut names = BTreeSet::new();
        for field in &fields {
            if !names.insert(field.name().to_owned()) {
                return Err(Refusal::DuplicateField {
                    field: field.name().to_owned(),
                });
            }
        }
        Ok(Self {
            fields,
            unknown: UnknownPolicy::Refuse,
        })
    }

    /// The same spec, with a different policy for undeclared fields.
    #[must_use]
    pub const fn with_unknown_policy(mut self, policy: UnknownPolicy) -> Self {
        self.unknown = policy;
        self
    }

    /// The declared fields, in declaration order.
    #[must_use]
    pub fn fields(&self) -> &[Field] {
        &self.fields
    }

    /// What happens to a field the spec does not declare.
    #[must_use]
    pub const fn unknown_policy(&self) -> UnknownPolicy {
        self.unknown
    }

    /// The field with this name, when the spec declares one.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|field| field.name() == name)
    }

    /// Check one object against this spec, appending what does not meet it.
    ///
    /// `path` is the location of the object itself, empty at the root. Every finding below it is
    /// addressed by that path plus the key, so a nested fault names where it is and not merely that
    /// it exists.
    pub(crate) fn check(&self, artifact: &str, value: &Value, path: &str, out: &mut Vec<Finding>) {
        let Some(object) = value.as_object() else {
            out.push(Finding::new(
                artifact,
                root_or(path),
                Code::WrongType,
                format!("expected an object, found {}", value.kind()),
                Vec::new(),
            ));
            return;
        };

        for field in &self.fields {
            match object.get(field.name()) {
                Some(value) => field.check(artifact, value, &child(path, field.name()), out),
                None if field.is_required() => out.push(Finding::new(
                    artifact,
                    root_or(&child(path, field.name())),
                    Code::MissingField,
                    format!(
                        "required field is absent; the spec declares it as {}",
                        field.field_type().word()
                    ),
                    vec![child(path, field.name())],
                )),
                None => {}
            }
        }

        if self.unknown == UnknownPolicy::Refuse {
            for key in object.keys() {
                if self.field(key).is_none() {
                    let at = child(path, key);
                    out.push(Finding::new(
                        artifact,
                        root_or(&at),
                        Code::UnknownField,
                        format!(
                            "the spec does not declare this field and its unknown-field policy is {}",
                            UnknownPolicy::Refuse.as_str()
                        ),
                        vec![at.clone()],
                    ));
                }
            }
        }
    }
}

impl Field {
    /// Check one value against this field's declared type.
    fn check(&self, artifact: &str, value: &Value, path: &str, out: &mut Vec<Finding>) {
        match self.field_type() {
            FieldType::Text => match value {
                Value::Text(text) if text.is_empty() => out.push(Finding::new(
                    artifact,
                    root_or(path),
                    Code::WrongType,
                    "expected non-empty text, found empty text".to_owned(),
                    vec![path.to_owned()],
                )),
                Value::Text(_) => {}
                other => out.push(wrong_type(artifact, path, "non-empty text", other)),
            },
            FieldType::TextList => {
                let Some(items) = value.as_list() else {
                    out.push(wrong_type(
                        artifact,
                        path,
                        "a list of non-empty text",
                        value,
                    ));
                    return;
                };
                for (index, item) in items.iter().enumerate() {
                    match item {
                        Value::Text(text) if !text.is_empty() => {}
                        other => out.push(wrong_type(
                            artifact,
                            &indexed(path, index),
                            "non-empty text",
                            other,
                        )),
                    }
                }
            }
            FieldType::Integer => {
                if !matches!(value, Value::Integer(_)) {
                    out.push(wrong_type(artifact, path, "an integer", value));
                }
            }
            FieldType::Boolean => {
                if !matches!(value, Value::Bool(_)) {
                    out.push(wrong_type(artifact, path, "a boolean", value));
                }
            }
            FieldType::ClosedTextSet(members) => match value.as_text() {
                Some(text) if members.contains(text) => {}
                Some(text) => out.push(Finding::new(
                    artifact,
                    root_or(path),
                    Code::NotInSet,
                    format!(
                        "{} is not one of: {}",
                        Value::text(text).describe(),
                        members.iter().cloned().collect::<Vec<_>>().join(", ")
                    ),
                    vec![path.to_owned()],
                )),
                None => out.push(wrong_type(artifact, path, "one of the declared set", value)),
            },
            FieldType::Object(spec) => spec.check(artifact, value, path, out),
            FieldType::ObjectList(spec) => {
                let Some(items) = value.as_list() else {
                    out.push(wrong_type(artifact, path, "a list of objects", value));
                    return;
                };
                for (index, item) in items.iter().enumerate() {
                    spec.check(artifact, item, &indexed(path, index), out);
                }
            }
        }
    }
}

/// A value that is not the declared type.
fn wrong_type(artifact: &str, path: &str, expected: &str, found: &Value) -> Finding {
    Finding::new(
        artifact,
        root_or(path),
        Code::WrongType,
        format!("expected {expected}, found {}", found.kind()),
        vec![path.to_owned()],
    )
}
