//! The document model: a value tree, the path that addresses it, and the document itself.
//!
//! A document arrives as a [`Value`], built by the caller. Nothing here parses text: a parse is a
//! format decision, and a format decision belongs to whatever read the file. What this crate needs
//! is a tree it can walk, and the tree is the same tree on every host because an object's keys are
//! held in a [`BTreeMap`] and never in the order they were inserted.

use std::collections::BTreeMap;

use crate::Refusal;

/// A value in a document.
///
/// Six shapes, and nothing else: no float, no timestamp, no unsigned integer, no set, no pair. A
/// shape outside these is not silently carried, because a type this crate has no rule for is a
/// value no rule can check. Integers are `i64`; a number with a fractional part has no
/// representation here on purpose, the same reason the canonicaliser refuses floats: there is no
/// arithmetic in this crate, so an approximation buys nothing.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Value {
    /// An explicit null.
    ///
    /// Null is a value, not an absence. It is present, it has a shape, and it satisfies no declared
    /// type: a key written with no value is refused rather than read as a key that was not written.
    Null,
    /// A boolean.
    Bool(bool),
    /// A signed 64-bit integer.
    Integer(i64),
    /// Text. Empty text is a value here; a schema field may refuse it, which is where that
    /// judgement belongs.
    Text(String),
    /// An ordered list. Order is content, so permuting a list is permuting the document.
    List(Vec<Value>),
    /// An object whose keys are sorted.
    Object(BTreeMap<String, Value>),
}

impl Value {
    /// Text.
    #[must_use]
    pub fn text(value: impl Into<String>) -> Self {
        Self::Text(value.into())
    }

    /// An integer.
    #[must_use]
    pub const fn integer(value: i64) -> Self {
        Self::Integer(value)
    }

    /// A boolean.
    #[must_use]
    pub const fn boolean(value: bool) -> Self {
        Self::Bool(value)
    }

    /// A list.
    #[must_use]
    pub const fn list(values: Vec<Self>) -> Self {
        Self::List(values)
    }

    /// An object, from key/value pairs in any order.
    ///
    /// The order they are given in cannot reach a finding: the keys land in a sorted map.
    #[must_use]
    pub fn object<S: Into<String>>(fields: impl IntoIterator<Item = (S, Self)>) -> Self {
        Self::Object(
            fields
                .into_iter()
                .map(|(key, value)| (key.into(), value))
                .collect(),
        )
    }

    /// The shape's name, as a finding writes it.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Bool(_) => "boolean",
            Self::Integer(_) => "integer",
            Self::Text(_) => "text",
            Self::List(_) => "list",
            Self::Object(_) => "object",
        }
    }

    /// Whether this is a value a rule can be judged against.
    ///
    /// Null is present and unjudgeable. Every relation in this crate asks [`present`](Self::present)
    /// first, so a key written as null is treated the way a reader treats it: as nothing said.
    #[must_use]
    pub const fn present(&self) -> bool {
        !matches!(self, Self::Null)
    }

    /// The text, when this is text.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value.as_str()),
            _ => None,
        }
    }

    /// The integer, when this is an integer.
    #[must_use]
    pub const fn as_integer(&self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(*value),
            _ => None,
        }
    }

    /// The list, when this is a list.
    #[must_use]
    pub fn as_list(&self) -> Option<&[Self]> {
        match self {
            Self::List(values) => Some(values.as_slice()),
            _ => None,
        }
    }

    /// The map, when this is an object.
    #[must_use]
    pub fn as_object(&self) -> Option<&BTreeMap<String, Self>> {
        match self {
            Self::Object(fields) => Some(fields),
            _ => None,
        }
    }

    /// The value a dotted path addresses, when every step of it is there.
    ///
    /// A path is identifiers separated by `.`, each optionally followed by `[n]` indices, so
    /// `release.checks[0].name` addresses the name of the first check. A segment that is empty, an
    /// index that is not a number, a step through a value of the wrong shape: all of them answer
    /// `None`, because a path that does not resolve is not a value.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&Self> {
        let mut current = self;
        for segment in path.split('.') {
            let (key, indices) = split_index(segment)?;
            current = current.as_object()?.get(key)?;
            for index in indices {
                current = current.as_list()?.get(index)?;
            }
        }
        Some(current)
    }

    /// A one-line rendering, for a finding's detail.
    ///
    /// Scalars are written as a reader would write them; text is quoted; a container is described
    /// by its size rather than dumped, so a detail stays one line and does not grow with the
    /// document.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Null => "null".to_owned(),
            Self::Bool(value) => value.to_string(),
            Self::Integer(value) => value.to_string(),
            Self::Text(value) => format!("{value:?}"),
            Self::List(values) => format!("a list of {}", values.len()),
            Self::Object(fields) => format!("an object of {}", fields.len()),
        }
    }
}

/// Split one path segment into its key and its indices, or `None` when it is not a segment.
fn split_index(segment: &str) -> Option<(&str, Vec<usize>)> {
    let (key, mut rest) = match segment.find('[') {
        Some(at) => (&segment[..at], &segment[at..]),
        None => (segment, ""),
    };
    if key.is_empty() {
        return None;
    }
    let mut indices = Vec::new();
    while !rest.is_empty() {
        let inner = rest.strip_prefix('[')?;
        let close = inner.find(']')?;
        let digits = &inner[..close];
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        indices.push(digits.parse().ok()?);
        rest = &inner[close + 1..];
    }
    Some((key, indices))
}

/// A path extended by one key.
pub(crate) fn child(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

/// A path extended by one list index.
pub(crate) fn indexed(path: &str, index: usize) -> String {
    format!("{path}[{index}]")
}

/// What is wrong with a name that must be one identifier, or `None` when it is one.
///
/// An identifier is what a key in a document can be spelled as: ASCII letters, digits, `_` and `-`,
/// starting with a letter, at most [`MAX_NAME`] long. No dot, no slash, no colon and no whitespace,
/// so a name can be half of a dotted path without becoming ambiguous.
pub(crate) fn identifier_problem(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("it is empty");
    }
    if name.len() > MAX_NAME {
        return Some("it is longer than the 64 characters a name may be");
    }
    let mut bytes = name.bytes();
    let first = bytes.next()?;
    if !first.is_ascii_alphabetic() {
        return Some("it does not start with an ASCII letter");
    }
    if !bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-') {
        return Some("it carries a character outside ASCII letters, digits, '_' and '-'");
    }
    None
}

/// What is wrong with a name that must be a dotted path of identifiers, or `None` when it is one.
///
/// A field path is one identifier or several separated by `.`. It is how a finding says where it is,
/// so an empty segment or an empty path is not a path.
pub(crate) fn path_problem(path: &str) -> Option<&'static str> {
    if path.is_empty() {
        return Some("it is empty");
    }
    for segment in path.split('.') {
        if let Some(problem) = identifier_problem(segment) {
            return Some(problem);
        }
    }
    None
}

/// The longest name this crate accepts, in bytes.
pub const MAX_NAME: usize = 64;

/// A declared artifact: an identifier, and the value tree it declares.
///
/// The body must be an object, because every layer below addresses a document by key. A document
/// that is a list or a scalar has no field to name in a finding, so it is refused at construction
/// rather than reported as a document with nothing wrong with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    id: String,
    body: Value,
}

impl Document {
    /// A document with `id` and `body`.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedDocument`] when the identifier is empty, is not printable ASCII, or has
    /// leading or trailing whitespace, and when the body is not an object.
    pub fn new(id: &str, body: Value) -> Result<Self, Refusal> {
        let problem = if id.is_empty() {
            Some("it is empty")
        } else if !id
            .bytes()
            .all(|byte| byte.is_ascii_graphic() || byte == b' ')
        {
            Some("it is not printable ASCII")
        } else if id.trim() != id {
            Some("it has leading or trailing whitespace")
        } else {
            None
        };
        if let Some(problem) = problem {
            return Err(Refusal::MalformedDocument {
                found: id.to_owned(),
                problem,
            });
        }
        if !matches!(body, Value::Object(_)) {
            return Err(Refusal::MalformedDocument {
                found: id.to_owned(),
                problem: "the body is not an object, so no field of it can be named",
            });
        }
        Ok(Self {
            id: id.to_owned(),
            body,
        })
    }

    /// The identifier a finding carries.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The value tree.
    #[must_use]
    pub const fn body(&self) -> &Value {
        &self.body
    }

    /// The value a dotted path addresses, when every step of it is there.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&Value> {
        self.body.get(path)
    }
}
