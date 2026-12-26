//! The answer: the bindings that permitted a write, or a coded refusal.

use std::fmt;

/// A permitted write, with every binding that permitted it.
///
/// A route is only built once every check has held, including the review token, so a route that
/// reports `protected: true` is evidence that the request carried the token the policy requires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// The family the identifier resolved to.
    pub family: String,
    /// The grant that covered it.
    pub grant: String,
    /// The branch rule the write routed through.
    pub branch_rule: String,
    /// The branch as the request named it, not as the pattern spelled it.
    pub branch: String,
    /// The path, as the request named it.
    pub path: String,
    /// Whether the branch rule is protected, so the token was checked and matched.
    pub protected: bool,
}

/// What the gate decided.
///
/// Exactly two shapes, because there is no third answer: a write is permitted with its bindings
/// recorded, or it is refused with a reason a ledger can hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Permitted, with the bindings that permitted it.
    Allowed(Route),
    /// Refused, with a coded reason.
    Refused(Refusal),
}

impl Verdict {
    /// The shape's name: `"allowed"` or `"refused"`.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Allowed(_) => "allowed",
            Self::Refused(_) => "refused",
        }
    }

    /// Whether the write is permitted.
    #[must_use]
    pub const fn allowed(&self) -> bool {
        matches!(self, Self::Allowed(_))
    }

    /// The refusal's stable code, or `None` when the write is permitted.
    #[must_use]
    pub const fn code(&self) -> Option<&'static str> {
        match self {
            Self::Allowed(_) => None,
            Self::Refused(refusal) => Some(refusal.code()),
        }
    }

    /// The refusal, when this verdict is one.
    #[must_use]
    pub const fn refusal(&self) -> Option<&Refusal> {
        match self {
            Self::Refused(refusal) => Some(refusal),
            Self::Allowed(_) => None,
        }
    }

    /// The route, when the write is permitted.
    #[must_use]
    pub const fn route(&self) -> Option<&Route> {
        match self {
            Self::Allowed(route) => Some(route),
            Self::Refused(_) => None,
        }
    }
}

/// Why a write was refused.
///
/// Every variant is a deny, and they are kept apart because an operator acts differently on a
/// misconfigured policy than on a request that is reaching for something nobody granted. Each
/// carries a stable [`code`](Self::code), so a caller can key on the code and a human can read the
/// message.
///
/// An unknown family, an unknown branch and an unknown grant are refusals, not errors: the request
/// is answered, and the answer is no. Nothing here falls back to a default, because a default is
/// how a write gets permitted that nobody declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A field of the request is empty or whitespace only.
    EmptyField {
        /// Which field.
        field: &'static str,
    },
    /// No branch rule matches the branch the request names.
    UnknownBranch {
        /// The branch as the request named it.
        branch: String,
    },
    /// No family prefix covers the identifier the request names.
    UnknownFamily {
        /// The identifier as the request named it.
        identifier: String,
    },
    /// The policy carries no grant by that id.
    UnknownGrant {
        /// The grant id the request claimed.
        grant: String,
    },
    /// The grant exists and was issued to someone else.
    PrincipalNotGrantee {
        /// The principal the request named.
        principal: String,
        /// The principal the grant was issued to.
        grantee: String,
    },
    /// The grant does not name the family the identifier resolved to.
    FamilyNotGranted {
        /// The family the identifier resolved to.
        family: String,
        /// The grant that was claimed.
        grant: String,
    },
    /// The grant does not name the branch rule the branch resolved to.
    BranchNotGranted {
        /// The branch rule that matched.
        rule: String,
        /// The grant that was claimed.
        grant: String,
    },
    /// The branch rule does not declare the family writable through it.
    FamilyNotWritable {
        /// The family the identifier resolved to.
        family: String,
        /// The branch rule that matched.
        rule: String,
    },
    /// The path sits outside every scope of the grant.
    PathOutOfScope {
        /// The path as the request named it.
        path: String,
        /// The grant that was claimed.
        grant: String,
    },
    /// The branch rule is protected and the request carries no review token.
    ReviewTokenMissing {
        /// The branch rule that demands it.
        rule: String,
    },
    /// The branch rule is protected and the request carries a different token.
    ReviewTokenInvalid {
        /// The branch rule that demands it.
        rule: String,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyField { .. } => "empty_field",
            Self::UnknownBranch { .. } => "unknown_branch",
            Self::UnknownFamily { .. } => "unknown_family",
            Self::UnknownGrant { .. } => "unknown_grant",
            Self::PrincipalNotGrantee { .. } => "principal_not_grantee",
            Self::FamilyNotGranted { .. } => "family_not_granted",
            Self::BranchNotGranted { .. } => "branch_not_granted",
            Self::FamilyNotWritable { .. } => "family_not_writable",
            Self::PathOutOfScope { .. } => "path_out_of_scope",
            Self::ReviewTokenMissing { .. } => "review_token_missing",
            Self::ReviewTokenInvalid { .. } => "review_token_invalid",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField { field } => write!(f, "request field {field:?} is empty"),
            Self::UnknownBranch { branch } => {
                write!(f, "no branch rule declares branch {branch:?}")
            }
            Self::UnknownFamily { identifier } => write!(
                f,
                "no declared family prefix covers identifier {identifier:?}"
            ),
            Self::UnknownGrant { grant } => write!(f, "the policy carries no grant {grant:?}"),
            Self::PrincipalNotGrantee { principal, grantee } => write!(
                f,
                "grant belongs to {grantee:?}, not to the requesting principal {principal:?}"
            ),
            Self::FamilyNotGranted { family, grant } => {
                write!(f, "grant {grant:?} does not cover family {family:?}")
            }
            Self::BranchNotGranted { rule, grant } => {
                write!(f, "grant {grant:?} does not name branch rule {rule:?}")
            }
            Self::FamilyNotWritable { family, rule } => write!(
                f,
                "branch rule {rule:?} does not declare family {family:?} writable through it"
            ),
            Self::PathOutOfScope { path, grant } => {
                write!(f, "path {path:?} is outside every scope of grant {grant:?}")
            }
            Self::ReviewTokenMissing { rule } => write!(
                f,
                "branch rule {rule:?} is protected: the request carries no review token"
            ),
            Self::ReviewTokenInvalid { rule } => write!(
                f,
                "branch rule {rule:?} is protected: the review token the request carries is not \
                 the one the policy requires"
            ),
        }
    }
}

impl std::error::Error for Refusal {}
