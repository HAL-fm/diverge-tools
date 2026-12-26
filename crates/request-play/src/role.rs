//! Generic role identifiers, in the naming-profile shape.
//!
//! A [`Role`] is a namespace and a role name (`<namespace>:<role>`); a [`RoleId`] is a role and a
//! local name (`<namespace>:<role>:<local>`). Nothing here knows which roles exist: the role arrives
//! as data, and the crate works in whatever vocabulary the deployment supplies. There is no default
//! role, no built-in vocabulary and no accepted spelling that was not declared.
//!
//! Only the shape is checked -- one segment of lowercase ASCII letters, digits, `.`, `_` or `-`,
//! with no padding, no `:` and no empty segment -- so a malformed identifier is refused where it is
//! built rather than much later, when it has already been written into a request.

use std::fmt;

/// The namespace a role is minted under when the caller does not name one.
pub const DEFAULT_NAMESPACE: &str = "diverge";

/// The longest one identifier segment may be, in bytes.
pub const MAX_SEGMENT_BYTES: usize = 128;

/// Why an identifier segment was refused.
///
/// The family is one type with a [`code`](Self::code), because every variant answers the same
/// question -- this segment is not in the shape an identifier segment has -- and a caller keys on the
/// code rather than on a variant it would have to match exhaustively.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentError {
    part: &'static str,
    value: String,
    code: &'static str,
    problem: &'static str,
}

impl IdentError {
    fn new(part: &'static str, value: &str, code: &'static str, problem: &'static str) -> Self {
        Self {
            part,
            value: value.to_owned(),
            code,
            problem,
        }
    }

    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.code
    }

    /// Which segment was refused: `"namespace"`, `"role"` or `"local name"`.
    #[must_use]
    pub const fn part(&self) -> &'static str {
        self.part
    }

    /// The segment that was refused, as it arrived.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    /// What was wrong with it.
    #[must_use]
    pub const fn problem(&self) -> &'static str {
        self.problem
    }
}

impl fmt::Display for IdentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {:?} is not an identifier segment: {}",
            self.part, self.value, self.problem
        )
    }
}

impl std::error::Error for IdentError {}

/// A role: a namespace and a role name, rendered `namespace:role`.
///
/// The role name is whatever the deployment calls it; this crate never supplies one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Role {
    namespace: String,
    name: String,
}

impl Role {
    /// A role under a namespace the caller names.
    ///
    /// # Errors
    ///
    /// [`IdentError`] with code `identifier_segment_empty`, `identifier_segment_overlong`,
    /// `identifier_segment_padded`, `identifier_segment_byte` or `identifier_segment_edge` for a
    /// namespace or role name that is not one lowercase ASCII segment.
    pub fn new(namespace: impl Into<String>, name: impl Into<String>) -> Result<Self, IdentError> {
        let namespace = namespace.into();
        let name = name.into();
        check_segment("namespace", &namespace)?;
        check_segment("role", &name)?;
        Ok(Self { namespace, name })
    }

    /// A role under [`DEFAULT_NAMESPACE`].
    ///
    /// # Errors
    ///
    /// As [`Role::new`], for the role name.
    pub fn in_default_namespace(name: impl Into<String>) -> Result<Self, IdentError> {
        Self::new(DEFAULT_NAMESPACE, name)
    }

    /// The namespace this role is minted under.
    #[must_use]
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// The role name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace, self.name)
    }
}

/// One role, and one local name within it: `namespace:role:local`.
///
/// A request, a step and an evidence subject are all named this way, which is what lets two
/// deployments talk about the same thing without sharing a vocabulary.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RoleId {
    role: Role,
    local: String,
}

impl RoleId {
    /// An identifier for `local` within `role`.
    ///
    /// # Errors
    ///
    /// [`IdentError`] for a local name that is not one lowercase ASCII segment.
    pub fn new(role: Role, local: impl Into<String>) -> Result<Self, IdentError> {
        let local = local.into();
        check_segment("local name", &local)?;
        Ok(Self { role, local })
    }

    /// The role this identifier belongs to.
    #[must_use]
    pub fn role(&self) -> &Role {
        &self.role
    }

    /// The local name within the role.
    #[must_use]
    pub fn local(&self) -> &str {
        &self.local
    }

    /// The identifier as text: `namespace:role:local`.
    #[must_use]
    pub fn text(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for RoleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.role, self.local)
    }
}

/// Check that `value` is one identifier segment.
fn check_segment(part: &'static str, value: &str) -> Result<(), IdentError> {
    if value.is_empty() {
        return Err(IdentError::new(
            part,
            value,
            "identifier_segment_empty",
            "it is empty",
        ));
    }
    if value.len() > MAX_SEGMENT_BYTES {
        return Err(IdentError::new(
            part,
            value,
            "identifier_segment_overlong",
            "it is longer than 128 bytes",
        ));
    }
    if value.trim() != value {
        return Err(IdentError::new(
            part,
            value,
            "identifier_segment_padded",
            "it carries whitespace around it",
        ));
    }
    if let Some(byte) = value.chars().find(|c| !is_segment_char(*c)) {
        return Err(IdentError::new(
            part,
            value,
            "identifier_segment_byte",
            if byte == ':' {
                "it carries the segment separator"
            } else {
                "it carries a character that is not a lowercase letter, a digit, '.' or '_' or '-'"
            },
        ));
    }
    let first = value.chars().next();
    let last = value.chars().next_back();
    let edge = |c: Option<char>| c.is_some_and(|c| matches!(c, '.' | '_' | '-'));
    if edge(first) || edge(last) {
        return Err(IdentError::new(
            part,
            value,
            "identifier_segment_edge",
            "it starts or ends with a separator",
        ));
    }
    Ok(())
}

/// Whether one character may appear in an identifier segment.
fn is_segment_char(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')
}
