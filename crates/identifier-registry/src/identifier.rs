//! The parts an identifier is made of.
//!
//! Each type exists for one reason: a value of it has passed the profile's grammar, and the only way
//! to get one is a successful [`classify`](crate::Profile::classify) against a profile that declares
//! it. A function that takes a `&Role` therefore does not have to re-check the role, and a function
//! that takes a `&str` cannot pretend the role was checked.
//!
//! | type | part | grammar |
//! |---|---|---|
//! | [`Prefix`] | the registered prefix, with its trailing separator | declared by the profile |
//! | [`Dialect`] | the segment between prefix and role, when the prefix declares a vocabulary | a name segment, declared by the profile |
//! | [`Role`] | the segment a profile declares | a name segment, declared by the profile |
//! | [`Id`] | the last segment | a name segment that may start with a digit |
//!
//! No value is normalised. What was classified is what is stored, so [`Identifier`] renders back to
//! the bytes it was parsed from. The reference behaviour this keeps: a case-insensitive scheme is a
//! decision for the profile's grammar, not something the classifier does behind the caller's back.

use std::fmt;

/// A registered prefix, including its trailing separator: `diverge:`.
///
/// The prefix keeps its root (`diverge`) as well, because a bare root is how a caller names a
/// namespace in prose and how a profile declares the root an identifier must not escape.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Prefix {
    text: String,
    root: String,
    separator: char,
}

impl Prefix {
    /// Build a prefix from text that already carries its trailing separator.
    ///
    /// The profile validates the text and knows the grammar's separator, so a prefix built here
    /// always ends with it; text that does not is kept whole as its own root rather than panicking.
    pub(crate) fn from_text(text: String, separator: char) -> Self {
        let root = match text.strip_suffix(separator) {
            Some(root) => root.to_owned(),
            None => text.clone(),
        };
        Self {
            text,
            root,
            separator,
        }
    }

    /// The prefix as declared, trailing separator included.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The prefix without its trailing separator.
    #[must_use]
    pub fn root(&self) -> &str {
        &self.root
    }

    /// The separator this prefix ends with.
    #[must_use]
    pub const fn separator(&self) -> char {
        self.separator
    }
}

impl fmt::Display for Prefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// The dialect segment of an identifier, when its prefix declares a vocabulary.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dialect(String);

impl Dialect {
    /// A dialect the profile has already declared.
    pub(crate) fn new(name: String) -> Self {
        Self(name)
    }

    /// The dialect as declared.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Dialect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The role segment of an identifier: what the identifier is about, generically.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Role(String);

impl Role {
    /// A role the profile has already declared.
    pub(crate) fn new(name: String) -> Self {
        Self(name)
    }

    /// The role as declared.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The id segment of an identifier.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(String);

impl Id {
    /// An id that has passed the id grammar.
    pub(crate) fn new(text: String) -> Self {
        Self(text)
    }

    /// The id as classified.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An identifier that classified cleanly: prefix, optional dialect, role, id.
///
/// Equality is part-by-part, so two identifiers are the same identifier when their parts are, which
/// is what makes a set of them usable as the target set a cross-reference is resolved against.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Identifier {
    prefix: Prefix,
    dialect: Option<Dialect>,
    role: Role,
    id: Id,
}

impl Identifier {
    pub(crate) fn new(prefix: Prefix, dialect: Option<Dialect>, role: Role, id: Id) -> Self {
        Self {
            prefix,
            dialect,
            role,
            id,
        }
    }

    /// The prefix this identifier was minted under.
    #[must_use]
    pub fn prefix(&self) -> &Prefix {
        &self.prefix
    }

    /// The dialect segment, when the prefix declares a vocabulary.
    #[must_use]
    pub fn dialect(&self) -> Option<&Dialect> {
        self.dialect.as_ref()
    }

    /// The role the identifier is about.
    #[must_use]
    pub fn role(&self) -> &Role {
        &self.role
    }

    /// The identifier's own id.
    #[must_use]
    pub fn id(&self) -> &Id {
        &self.id
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let separator = self.prefix.separator();
        match &self.dialect {
            Some(dialect) => write!(
                f,
                "{}{}{}{}{}{}",
                self.prefix, dialect, separator, self.role, separator, self.id
            ),
            None => write!(f, "{}{}{}{}", self.prefix, self.role, separator, self.id),
        }
    }
}
