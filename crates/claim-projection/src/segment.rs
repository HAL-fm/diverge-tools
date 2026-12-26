//! Names: a group, an attribute within it, and a source, in the naming layer's shape.
//!
//! This crate is handed its vocabulary. It knows what a group and an attribute are, and it knows
//! the shape a name must have, so that a name it accepts can be carried into a naming profile's
//! identifier without a second, different opinion about what a name is. It knows no group, no
//! attribute and no source by name: [`Group`], [`AttributeName`] and [`SourceId`] are all values
//! the caller declares.
//!
//! The shape is the naming layer's own segment shape: lowercase ASCII alphanumerics, with `.`, `_`
//! and `-` allowed between them. A name begins with an alphanumeric, ends with one, and never
//! holds two separators in a row, so `subject.placement` is one name while `subject..placement`,
//! `-role` and `role.` are not. Names this crate accepts are a subset of the names that layer
//! accepts, so accepting one here never mints something the layer would refuse.
//!
//! Case is not folded and nothing is normalised. `Role` is refused rather than read as `role`,
//! because a name this crate folded would be a name the caller never declared, and two spellings
//! that arrive as one are two different things that silently became the same.

use std::fmt;

use crate::Refusal;

/// The longest name this crate accepts, in bytes.
pub const MAX_SEGMENT_LEN: usize = 63;

/// Whether a byte is one of the separators a name may hold between alphanumerics.
const fn is_separator(byte: u8) -> bool {
    matches!(byte, b'.' | b'_' | b'-')
}

/// What is wrong with a string that is not a name, when something is.
fn problem(text: &str) -> Option<&'static str> {
    if text.is_empty() {
        return Some("it is empty");
    }
    if text.len() > MAX_SEGMENT_LEN {
        return Some("it is longer than 63 bytes");
    }
    let bytes = text.as_bytes();
    let Some(first) = bytes.first() else {
        return Some("it is empty");
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return Some("it does not begin with a lowercase letter or a digit");
    }
    if !bytes
        .iter()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || is_separator(*byte))
    {
        return Some(
            "it holds a character that is not a lowercase letter, a digit, '.', '_' or '-'",
        );
    }
    if bytes
        .windows(2)
        .any(|pair| is_separator(pair[0]) && is_separator(pair[1]))
    {
        return Some("it holds two separators in a row");
    }
    if bytes.last().is_some_and(|last| is_separator(*last)) {
        return Some("it ends with a separator");
    }
    None
}

/// A validated name segment.
///
/// Compared byte for byte and ordered as text, so a set of names has one order no matter how it
/// was built. See the module documentation for the shape.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Segment(String);

impl Segment {
    /// Read a segment, refusing anything that is not one.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedName`] naming the problem.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        Self::parse_as("segment", text)
    }

    /// Read a segment that is one part of a named thing, so a refusal can say which part.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedName`] carrying `kind` and naming the problem.
    pub(crate) fn parse_as(kind: &'static str, text: &str) -> Result<Self, Refusal> {
        match problem(text) {
            Some(problem) => Err(Refusal::MalformedName {
                kind,
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self(text.to_owned())),
        }
    }

    /// The segment as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Segment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A claim group: the half of an attribute's full name that says what the attribute is about.
///
/// The group is declared by the caller and by the whitelist, never by this crate. It has the shape
/// of a name segment, so `subject.placement` is a group.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Group(Segment);

impl Group {
    /// Read a group name, refusing anything that is not one.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedName`] naming the problem.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        Segment::parse_as("group", text).map(Self)
    }

    /// The group name as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The name of one attribute inside a group.
///
/// It has the shape of a name segment and nothing else: what an attribute means is the caller's
/// business, and a name this crate does not recognise is simply a name no whitelist declared.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AttributeName(Segment);

impl AttributeName {
    /// Read an attribute name, refusing anything that is not one.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedName`] naming the problem.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        Segment::parse_as("attribute", text).map(Self)
    }

    /// The attribute name as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for AttributeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The identity of a thing that made a claim: a directory, a ledger, an agent.
///
/// A source is ranked by [`crate::Precedence`], so it has the shape of a name segment. What a
/// source *is* stays outside this crate; all that matters here is that two claims from one source
/// are from one source, and that a source the precedence does not rank refuses the projection.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceId(Segment);

impl SourceId {
    /// Read a source name, refusing anything that is not one.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedName`] naming the problem.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        Segment::parse_as("source", text).map(Self)
    }

    /// The source name as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for SourceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
