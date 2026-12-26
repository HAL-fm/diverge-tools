//! The claims: who said what about which attribute, and how they say they came by it.
//!
//! A [`Claim`] is one source speaking about one [`Group`], carrying [`Attribute`]s that each hold a
//! name, a value, and an [`Assertion`] saying whether the value was asserted from evidence or
//! derived. Nothing here is trusted: the claim is the input to the projection, and the projection is
//! where a derived value has to earn its way in.
//!
//! Values are compared exactly. Two values that differ by case, spacing or order are two values,
//! and a comparison that folded them would let an assertion of `Admin` stand for a principal's
//! `admin`, which is a value neither of them wrote.

use std::fmt;

use crate::Refusal;
use crate::segment::{AttributeName, Group, SourceId};

/// How a claim came by a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Assertion {
    /// The claim states the value from evidence it holds. The projection does not ask the principal
    /// about it.
    Asserted,
    /// The claim worked the value out. It reaches the output only when the verified principal holds
    /// the same attribute at the same value, and what reaches the output is the principal's value.
    /// See [`crate::Projector::project`].
    Derived,
}

impl Assertion {
    /// Whether this assertion needs the verified principal to back it.
    #[must_use]
    pub const fn needs_backing(self) -> bool {
        matches!(self, Self::Derived)
    }

    /// The wire spelling, for a log line or a refusal message.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Asserted => "asserted",
            Self::Derived => "derived",
        }
    }
}

impl fmt::Display for Assertion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A claim's value.
///
/// Compared exactly, and never normalised on the way in: see the module documentation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Value {
    /// A text scalar.
    Text(String),
    /// A signed decimal integer.
    Number(i64),
    /// `true` or `false`.
    Flag(bool),
    /// A list of text scalars, in the order the claim gave them.
    List(Vec<String>),
}

impl Value {
    /// A text value.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    /// An integer value.
    #[must_use]
    pub const fn number(number: i64) -> Self {
        Self::Number(number)
    }

    /// A boolean value.
    #[must_use]
    pub const fn flag(flag: bool) -> Self {
        Self::Flag(flag)
    }

    /// A list value.
    #[must_use]
    pub fn list(items: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::List(items.into_iter().map(Into::into).collect())
    }

    /// The kind of value this is, as a word a refusal can use.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Text(_) => "text",
            Self::Number(_) => "number",
            Self::Flag(_) => "flag",
            Self::List(_) => "list",
        }
    }

    /// The text this value carries, when it carries text.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The integer this value carries, when it carries one.
    #[must_use]
    pub const fn as_number(&self) -> Option<i64> {
        match self {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    /// The boolean this value carries, when it carries one.
    #[must_use]
    pub const fn as_flag(&self) -> Option<bool> {
        match self {
            Self::Flag(flag) => Some(*flag),
            _ => None,
        }
    }

    /// The list this value carries, when it carries one.
    #[must_use]
    pub fn as_list(&self) -> Option<&[String]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => write!(f, "{text:?}"),
            Self::Number(number) => write!(f, "{number}"),
            Self::Flag(true) => f.write_str("true"),
            Self::Flag(false) => f.write_str("false"),
            Self::List(items) => write!(f, "{items:?}"),
        }
    }
}

/// One attribute's full name: the group it belongs to and the name it has inside that group.
///
/// Two halves, both validated, so a qualifier is always a name a whitelist could declare. Rendered
/// as `group/attribute`, which is unambiguous even when the group itself is dotted.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Qualifier {
    group: Group,
    attribute: AttributeName,
}

impl Qualifier {
    /// A qualifier over a group and an attribute name.
    #[must_use]
    pub const fn new(group: Group, attribute: AttributeName) -> Self {
        Self { group, attribute }
    }

    /// The group half.
    #[must_use]
    pub const fn group(&self) -> &Group {
        &self.group
    }

    /// The attribute half.
    #[must_use]
    pub const fn attribute(&self) -> &AttributeName {
        &self.attribute
    }
}

impl fmt::Display for Qualifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.group, self.attribute)
    }
}

/// One attribute a claim carries: a name, a value, and how the claim came by it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    name: AttributeName,
    value: Value,
    assertion: Assertion,
}

impl Attribute {
    /// An attribute with an explicit assertion.
    #[must_use]
    pub const fn new(name: AttributeName, value: Value, assertion: Assertion) -> Self {
        Self {
            name,
            value,
            assertion,
        }
    }

    /// An attribute the claim states from evidence it holds.
    #[must_use]
    pub const fn asserted(name: AttributeName, value: Value) -> Self {
        Self::new(name, value, Assertion::Asserted)
    }

    /// An attribute the claim derived.
    ///
    /// Naming a value here is not the same as being entitled to it: the projection copies a
    /// derived value only where the verified principal holds the same attribute at the same value.
    #[must_use]
    pub const fn derived(name: AttributeName, value: Value) -> Self {
        Self::new(name, value, Assertion::Derived)
    }

    /// The attribute name.
    #[must_use]
    pub const fn name(&self) -> &AttributeName {
        &self.name
    }

    /// The value this attribute carries.
    #[must_use]
    pub const fn value(&self) -> &Value {
        &self.value
    }

    /// How the claim came by the value.
    #[must_use]
    pub const fn assertion(&self) -> Assertion {
        self.assertion
    }
}

/// One source's claims about one group.
///
/// A claim is refused when it carries no attributes: a claim that asserts nothing was built wrong,
/// and refusing it is cheaper than carrying a no-op through the merge. A claim may name an
/// attribute more than once; if the values agree that is one value, and if they disagree the merge
/// refuses it as [`Refusal::ConflictingValues`], because one source holding two opinions is the one
/// tie precedence cannot break.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    source: SourceId,
    group: Group,
    attributes: Vec<Attribute>,
}

impl Claim {
    /// A claim by one source about one group.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyClaim`] when the claim carries no attributes.
    pub fn new(
        source: SourceId,
        group: Group,
        attributes: Vec<Attribute>,
    ) -> Result<Self, Refusal> {
        if attributes.is_empty() {
            return Err(Refusal::EmptyClaim {
                source: source.as_str().to_owned(),
            });
        }
        Ok(Self {
            source,
            group,
            attributes,
        })
    }

    /// The source that made the claim.
    #[must_use]
    pub const fn source(&self) -> &SourceId {
        &self.source
    }

    /// The group the claim speaks about.
    #[must_use]
    pub const fn group(&self) -> &Group {
        &self.group
    }

    /// The attributes the claim carries, in the order it carried them.
    #[must_use]
    pub fn attributes(&self) -> &[Attribute] {
        &self.attributes
    }
}
