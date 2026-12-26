//! Configuration refusals: a policy that cannot be trusted to know what it declares is not built.
//!
//! Every variant here is a construction error, returned by [`Policy::new`](crate::Policy::new) or
//! by one of the data constructors it calls. None of them is reachable from a request: a request
//! is answered with a [`Refusal`](crate::Refusal), and a policy is either whole or absent.

use std::fmt;

/// Why a policy was not built.
///
/// A malformed policy is refused at construction rather than reported per call, because a policy
/// whose references do not resolve would have to decide at call time what an unresolved name meant,
/// and deciding is how a write gets permitted that nobody declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// A required name, prefix, path or token is empty or whitespace only.
    EmptyField {
        /// Which field.
        what: &'static str,
    },
    /// A required name carries leading or trailing whitespace.
    Padded {
        /// Which field.
        what: &'static str,
    },
    /// A family prefix contains whitespace, so a literal comparison could never see it.
    InvalidPrefix {
        /// The prefix as it was supplied.
        prefix: String,
    },
    /// A branch pattern, a path scope or a branch name is not a well formed name.
    InvalidName {
        /// What kind of name was refused.
        what: &'static str,
        /// The value as it was supplied.
        value: String,
    },
    /// A branch pattern is malformed: an empty segment, a traversing segment, a wildcard that is
    /// not a whole segment, or padding.
    InvalidPattern {
        /// The rule that declared it.
        rule: String,
        /// The pattern as it was supplied.
        pattern: String,
    },
    /// A list that must carry at least one entry is empty.
    EmptyList {
        /// Which list.
        what: &'static str,
    },
    /// The same entry appears twice in one list.
    DuplicateListEntry {
        /// Which list.
        what: &'static str,
        /// The entry that repeats.
        entry: String,
    },
    /// Two families declare the same prefix, so a longest-prefix match has no unique answer.
    DuplicateFamily {
        /// The prefix both families declared.
        prefix: String,
    },
    /// Two branch rules carry the same name, so a grant can no longer say which it meant.
    DuplicateBranchRule {
        /// The rule name both declared.
        name: String,
    },
    /// Two grants carry the same id, so a request can no longer say which it claimed.
    DuplicateGrant {
        /// The grant id both declared.
        id: String,
    },
    /// Two branch rules would match the same branch name, and routing takes the first match, so
    /// the later rule would be silently shadowed.
    OverlappingBranchRules {
        /// The rule declared first, which would win.
        first: String,
        /// The rule it would shadow.
        second: String,
        /// A branch name both of them match.
        branch: String,
    },
    /// A branch rule or a grant names a family the policy does not declare.
    UnknownFamilyReference {
        /// The rule or grant that carries the reference.
        owner: String,
        /// The family name it names.
        family: String,
    },
    /// A grant names a branch rule the policy does not declare.
    UnknownBranchReference {
        /// The grant that carries the reference.
        grant: String,
        /// The rule name it names.
        rule: String,
    },
    /// A branch rule is declared protected and the policy carries no review token, so no request
    /// could ever satisfy the protection it declares.
    ProtectedWithoutToken {
        /// The rule that is protected.
        rule: String,
    },
    /// The policy declares no identifier family or no branch rule.
    EmptyPolicy,
}

impl ConfigError {
    /// A stable code for this error, so a caller can key on it rather than on the message.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyField { .. } => "empty_field",
            Self::Padded { .. } => "padded_field",
            Self::InvalidPrefix { .. } => "invalid_prefix",
            Self::InvalidName { .. } => "invalid_name",
            Self::InvalidPattern { .. } => "invalid_pattern",
            Self::EmptyList { .. } => "empty_list",
            Self::DuplicateListEntry { .. } => "duplicate_list_entry",
            Self::DuplicateFamily { .. } => "duplicate_family",
            Self::DuplicateBranchRule { .. } => "duplicate_branch_rule",
            Self::DuplicateGrant { .. } => "duplicate_grant",
            Self::OverlappingBranchRules { .. } => "overlapping_branch_rules",
            Self::UnknownFamilyReference { .. } => "unknown_family_reference",
            Self::UnknownBranchReference { .. } => "unknown_branch_reference",
            Self::ProtectedWithoutToken { .. } => "protected_without_token",
            Self::EmptyPolicy => "empty_policy",
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField { what } => write!(f, "policy field {what:?} is empty"),
            Self::Padded { what } => {
                write!(f, "policy field {what:?} carries padding around it")
            }
            Self::InvalidPrefix { prefix } => write!(
                f,
                "family prefix {prefix:?} carries whitespace, so a literal comparison could never \
                 match it"
            ),
            Self::InvalidName { what, value } => {
                write!(f, "{what} {value:?} is not a well formed name")
            }
            Self::InvalidPattern { rule, pattern } => write!(
                f,
                "branch rule {rule:?} declares pattern {pattern:?}: a pattern is segments joined \
                 by '/', each either literal or exactly '*', with no empty, '.', '..' or padded \
                 segment"
            ),
            Self::EmptyList { what } => write!(f, "policy declares no {what}"),
            Self::DuplicateListEntry { what, entry } => {
                write!(f, "{what} list carries {entry:?} twice")
            }
            Self::DuplicateFamily { prefix } => {
                write!(f, "two families declare the prefix {prefix:?}")
            }
            Self::DuplicateBranchRule { name } => {
                write!(f, "two branch rules are named {name:?}")
            }
            Self::DuplicateGrant { id } => write!(f, "two grants are named {id:?}"),
            Self::OverlappingBranchRules {
                first,
                second,
                branch,
            } => write!(
                f,
                "branch rules {first:?} and {second:?} both match {branch:?}; routing takes the \
                 first match, so the later rule would be shadowed"
            ),
            Self::UnknownFamilyReference { owner, family } => write!(
                f,
                "{owner:?} names family {family:?}, which the policy does not declare"
            ),
            Self::UnknownBranchReference { grant, rule } => write!(
                f,
                "grant {grant:?} names branch rule {rule:?}, which the policy does not declare"
            ),
            Self::ProtectedWithoutToken { rule } => write!(
                f,
                "branch rule {rule:?} is protected and the policy carries no review token, so no \
                 request could satisfy it"
            ),
            Self::EmptyPolicy => f.write_str(
                "policy declares no identifier family or no branch rule, so it would refuse \
                 everything by construction rather than by decision",
            ),
        }
    }
}

impl std::error::Error for ConfigError {}

/// A required value, trimmed and non-empty.
pub(crate) fn require<'a>(value: &'a str, what: &'static str) -> Result<&'a str, ConfigError> {
    if value.trim().is_empty() {
        return Err(ConfigError::EmptyField { what });
    }
    if value.trim() != value {
        return Err(ConfigError::Padded { what });
    }
    Ok(value)
}

/// Refuse a list that carries the same entry twice, keeping declaration order.
pub(crate) fn unique(entries: &[String], what: &'static str) -> Result<(), ConfigError> {
    for (index, entry) in entries.iter().enumerate() {
        if entries[..index].contains(entry) {
            return Err(ConfigError::DuplicateListEntry {
                what,
                entry: entry.clone(),
            });
        }
    }
    Ok(())
}
