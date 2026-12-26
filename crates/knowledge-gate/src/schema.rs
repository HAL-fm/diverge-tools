//! The schema as data: which keys a document must carry, and what type each value must be.
//!
//! Nothing in this crate knows a key name. A [`Schema`] is built from [`KeyDecl`]s, so a deployment
//! that is not the one this was extracted from declares its own vocabulary - `title`, `owner`,
//! `status`, whatever its documents carry - and the gate has no opinion about any of them until it
//! is told.
//!
//! # Fail closed
//!
//! A required key that is absent is [`crate::Error::MissingField`]. A key the schema does not
//! declare is [`crate::Error::UnknownKey`], because a field the gate does not classify is a field
//! nothing checks, and passing it through would make the schema advisory. A value of the wrong type
//! is [`crate::Error::WrongType`], naming the type the schema declared and the shape the document
//! wrote. A null - `key:` with nothing after it - is a value of no type at all and is refused for
//! every kind.
//!
//! No key has a default. An optional key that is absent is simply not in [`Fields`], and the
//! accessor for it answers [`crate::Error::MissingField`] rather than an empty string, an empty
//! list or a zero.
//!
//! # Reference kinds
//!
//! [`Kind::Reference`] and [`Kind::ReferenceList`] are text and a list of text here; what makes them
//! references is that [`crate::Gate`] passes their values through the same namespace and repository
//! check as a link in the body. An empty reference is refused as a wrong type, so a field that
//! declares a reference always holds at least one token.

use std::collections::{BTreeMap, BTreeSet};

use crate::Error;
use crate::frontmatter::{Entry, Frontmatter, RawValue};

/// A type a declared key may carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// One non-empty scalar.
    Text,
    /// A block list of non-empty scalars.
    TextList,
    /// A signed decimal integer.
    Integer,
    /// `true` or `false`, and nothing else.
    Boolean,
    /// One non-empty scalar that must resolve inside the declared namespace.
    Reference,
    /// A block list of non-empty scalars that must each resolve inside the declared namespace.
    ReferenceList,
}

impl Kind {
    /// Every kind, in the order this crate documents them.
    pub const ALL: [Self; 6] = [
        Self::Text,
        Self::TextList,
        Self::Integer,
        Self::Boolean,
        Self::Reference,
        Self::ReferenceList,
    ];

    /// The wire spelling, which is also the word a schema is written with.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::TextList => "text-list",
            Self::Integer => "integer",
            Self::Boolean => "boolean",
            Self::Reference => "reference",
            Self::ReferenceList => "reference-list",
        }
    }

    /// Whether this kind carries references, so the gate has to resolve its values.
    #[must_use]
    pub const fn is_reference(self) -> bool {
        matches!(self, Self::Reference | Self::ReferenceList)
    }

    /// Read the word a schema declares, refusing anything outside this crate's vocabulary.
    ///
    /// A schema that arrives as text is data like any other, and a kind this crate does not know is
    /// refused rather than mapped onto the nearest one it does.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidSchema`] naming the word.
    pub fn parse(word: &str) -> Result<Self, Error> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == word)
            .ok_or_else(|| Error::InvalidSchema {
                detail: format!(
                    "{word:?} is not a kind; expected one of text, text-list, integer, boolean, \
                     reference, reference-list"
                ),
            })
    }
}

/// One declared key: its name, its type, and whether the document must carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyDecl {
    /// The key's name, as the document writes it.
    pub name: String,
    /// The type its value must be.
    pub kind: Kind,
    /// Whether a document without it is refused.
    pub required: bool,
}

impl KeyDecl {
    /// A key every document must carry.
    #[must_use]
    pub fn required(name: impl Into<String>, kind: Kind) -> Self {
        Self {
            name: name.into(),
            kind,
            required: true,
        }
    }

    /// A key a document may omit.
    ///
    /// Omission is not a default: the key is absent from [`Fields`], and reading it is refused.
    #[must_use]
    pub fn optional(name: impl Into<String>, kind: Kind) -> Self {
        Self {
            name: name.into(),
            kind,
            required: false,
        }
    }
}

/// A declared schema: the keys a document may carry, and the type of each.
///
/// The declaration order is the order the gate reports refusals in, so two runs over the same
/// schema and the same document refuse for the same reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    keys: Vec<KeyDecl>,
}

impl Schema {
    /// A schema over these declarations.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidSchema`] when the declaration is empty (a schema that declares nothing would
    /// accept any document), when a name is not a key name, or when a name is declared twice (the
    /// schema would not say what type the key has).
    pub fn new(keys: Vec<KeyDecl>) -> Result<Self, Error> {
        if keys.is_empty() {
            return Err(Error::InvalidSchema {
                detail: "a schema declares no keys, so it would accept any document".to_owned(),
            });
        }
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for decl in &keys {
            if !is_key(&decl.name) {
                return Err(Error::InvalidSchema {
                    detail: format!(
                        "{:?} is not a key name; a key is A-Za-z0-9, `_`, `-` and `.` with no \
                         spaces",
                        decl.name
                    ),
                });
            }
            if !seen.insert(decl.name.as_str()) {
                return Err(Error::InvalidSchema {
                    detail: format!(
                        "key {:?} is declared twice, so the schema is ambiguous about its type",
                        decl.name
                    ),
                });
            }
        }
        Ok(Self { keys })
    }

    /// The declarations, in the order they were made.
    #[must_use]
    pub fn keys(&self) -> &[KeyDecl] {
        &self.keys
    }

    /// How many keys the schema declares.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether the schema declares nothing. Always false: [`Schema::new`] refuses an empty one.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The declaration for a key, when the schema declares it.
    #[must_use]
    pub fn declaration(&self, name: &str) -> Option<&KeyDecl> {
        self.keys.iter().find(|decl| decl.name == name)
    }

    /// Validate a block against this schema and return its values.
    ///
    /// The order of checks is fixed: an undeclared key first, in document order, so a typo is
    /// reported where it is written; then an absent required key, in declaration order; then the
    /// type of every key the document carries, in declaration order.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownKey`], [`Error::MissingField`] or [`Error::WrongType`].
    pub fn validate(&self, frontmatter: &Frontmatter) -> Result<Fields, Error> {
        for entry in &frontmatter.entries {
            if self.declaration(&entry.key).is_none() {
                return Err(Error::UnknownKey {
                    key: entry.key.clone(),
                    line: entry.line,
                });
            }
        }
        for decl in &self.keys {
            if decl.required && frontmatter.entry(&decl.name).is_none() {
                return Err(Error::MissingField {
                    key: decl.name.clone(),
                });
            }
        }
        let mut values: BTreeMap<String, FieldValue> = BTreeMap::new();
        for decl in &self.keys {
            let Some(entry) = frontmatter.entry(&decl.name) else {
                continue;
            };
            values.insert(decl.name.clone(), typed(decl, entry)?);
        }
        Ok(Fields { values })
    }
}

/// Whether a string is a key name.
fn is_key(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

/// One value judged against its declaration.
fn typed(decl: &KeyDecl, entry: &Entry) -> Result<FieldValue, Error> {
    let wrong = |found: &str| Error::WrongType {
        key: decl.name.clone(),
        line: Some(entry.line),
        expected: decl.kind.as_str(),
        found: found.to_owned(),
    };
    match (&entry.value, decl.kind) {
        (RawValue::Absent, _) => Err(wrong("no value")),
        (RawValue::Scalar(text), Kind::Text | Kind::Reference) => {
            if text.trim().is_empty() {
                return Err(wrong("an empty scalar"));
            }
            Ok(FieldValue::Text(text.clone()))
        }
        (RawValue::Scalar(text), Kind::Integer) => {
            if text.trim() != text {
                return Err(wrong("a scalar with surrounding whitespace"));
            }
            text.parse::<i64>()
                .map(FieldValue::Integer)
                .map_err(|_| wrong("a scalar that is not a signed decimal integer"))
        }
        (RawValue::Scalar(text), Kind::Boolean) => match text.as_str() {
            "true" => Ok(FieldValue::Boolean(true)),
            "false" => Ok(FieldValue::Boolean(false)),
            _ => Err(wrong("a scalar that is not `true` or `false`")),
        },
        (RawValue::List(items), Kind::TextList | Kind::ReferenceList) => {
            if items.is_empty() {
                return Err(wrong("an empty list"));
            }
            if items.iter().any(|item| item.value.trim().is_empty()) {
                return Err(wrong("a list holding an empty item"));
            }
            Ok(FieldValue::Texts(
                items.iter().map(|item| item.value.clone()).collect(),
            ))
        }
        (RawValue::Scalar(_), Kind::TextList | Kind::ReferenceList) => Err(wrong("a scalar")),
        (RawValue::List(_), _) => Err(wrong("a list")),
    }
}

/// A value the schema accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldValue {
    /// A non-empty scalar.
    Text(String),
    /// A non-empty block list.
    Texts(Vec<String>),
    /// A signed decimal integer.
    Integer(i64),
    /// A boolean.
    Boolean(bool),
}

impl FieldValue {
    /// The kind this value would satisfy.
    ///
    /// A reference is text, so a value declared as [`Kind::Reference`] answers [`Kind::Text`] here.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        match self {
            Self::Text(_) => Kind::Text,
            Self::Texts(_) => Kind::TextList,
            Self::Integer(_) => Kind::Integer,
            Self::Boolean(_) => Kind::Boolean,
        }
    }
}

/// The values a document's block carries, after the schema accepted them.
///
/// A key that is absent has no entry. There is no accessor that substitutes a value for one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fields {
    values: BTreeMap<String, FieldValue>,
}

impl Fields {
    /// The value of a key, when the document carries it.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&FieldValue> {
        self.values.get(key)
    }

    /// The keys the document carries, sorted.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.values.keys().map(String::as_str)
    }

    /// How many keys the document carries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether the document carries no keys at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The scalar a text or reference key carries.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] when the key is absent or the schema does not declare it, or
    /// [`Error::WrongType`] when it holds something other than text.
    pub fn text(&self, key: &str) -> Result<&str, Error> {
        match self.field(key)? {
            FieldValue::Text(text) => Ok(text),
            other => Err(mismatch(key, Kind::Text, other)),
        }
    }

    /// The list a text-list or reference-list key carries.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] when the key is absent, or [`Error::WrongType`] when it holds
    /// something other than a list.
    pub fn texts(&self, key: &str) -> Result<&[String], Error> {
        match self.field(key)? {
            FieldValue::Texts(items) => Ok(items),
            other => Err(mismatch(key, Kind::TextList, other)),
        }
    }

    /// The integer an integer key carries.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] when the key is absent, or [`Error::WrongType`] when it holds
    /// something other than an integer.
    pub fn integer(&self, key: &str) -> Result<i64, Error> {
        match self.field(key)? {
            FieldValue::Integer(value) => Ok(*value),
            other => Err(mismatch(key, Kind::Integer, other)),
        }
    }

    /// The boolean a boolean key carries.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] when the key is absent, or [`Error::WrongType`] when it holds
    /// something other than a boolean.
    pub fn boolean(&self, key: &str) -> Result<bool, Error> {
        match self.field(key)? {
            FieldValue::Boolean(value) => Ok(*value),
            other => Err(mismatch(key, Kind::Boolean, other)),
        }
    }

    /// The value of a key, refusing absence.
    fn field(&self, key: &str) -> Result<&FieldValue, Error> {
        self.values.get(key).ok_or_else(|| Error::MissingField {
            key: key.to_owned(),
        })
    }
}

/// A refusal for an accessor that asked for the wrong kind.
fn mismatch(key: &str, expected: Kind, found: &FieldValue) -> Error {
    Error::WrongType {
        key: key.to_owned(),
        line: None,
        expected: expected.as_str(),
        found: found.kind().as_str().to_owned(),
    }
}
