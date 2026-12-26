//! An identifier family: one prefix, and the role or namespace root it names.

use crate::error::{ConfigError, require};

/// An identifier family: a declared prefix and the name of the role or namespace root it carries.
///
/// The shape is the naming layer's, borrowed and not depended on: a family is what a naming profile
/// calls a role bound to a prefix (`diverge:participant:`) or a namespace root
/// (`urn:diverge:`), and this crate reads that pair as data so no profile type is in its
/// dependency list and no profile name is in its source.
///
/// A family matches by prefix, longest first, so a nested root does not swallow the role beneath
/// it, and it matches only what sits *under* the prefix: the prefix on its own is a declaration,
/// not an instance, and is not a writable identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Family {
    name: String,
    prefix: String,
}

impl Family {
    /// A family: a name for an operator to read, and the literal prefix it claims.
    ///
    /// # Errors
    /// [`ConfigError::EmptyField`] for an empty name or prefix, [`ConfigError::Padded`] for one
    /// with leading or trailing whitespace, and [`ConfigError::InvalidPrefix`] for a prefix with
    /// whitespace inside it -- the prefix is compared literally, and whitespace inside it is a
    /// match nobody can see.
    pub fn new(name: &str, prefix: &str) -> Result<Self, ConfigError> {
        let name = require(name, "family name")?;
        let prefix = require(prefix, "family prefix")?;
        if prefix.chars().any(char::is_whitespace) {
            return Err(ConfigError::InvalidPrefix {
                prefix: prefix.to_owned(),
            });
        }
        Ok(Self {
            name: name.to_owned(),
            prefix: prefix.to_owned(),
        })
    }

    /// The name this family is declared and referenced by.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The literal prefix: a role binding or a namespace root, with no wildcard.
    #[must_use]
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// Whether an identifier is an instance of this family.
    ///
    /// It must start with the prefix and carry something after it. A bare prefix is how a family is
    /// declared, not an identifier anyone writes, so it is not a member.
    #[must_use]
    pub fn contains(&self, identifier: &str) -> bool {
        identifier.len() > self.prefix.len() && identifier.starts_with(self.prefix.as_str())
    }
}
