//! The identifier grammar: a prefix, two role names, and the one rule a canonical identifier meets.
//!
//! An identifier is three parts separated by `:` - a prefix, a role and a name:
//!
//! ```text
//! <prefix>:<role>:<name>          net:intranet:a
//! ```
//!
//! The prefix and both role names are the caller's ([`Grammar::new`]); the neutral default is
//! `net`, `intranet` and `host` ([`Grammar::neutral`]). The name is `[a-z0-9][a-z0-9._-]*`: a
//! lowercase letter or a digit, then any number of lowercase letters, digits, dots, underscores and
//! hyphens.
//!
//! # The whole string, not a match somewhere inside it
//!
//! [`Grammar::classify`] matches the identifier against the whole of its text. A name that ends in
//! a newline is not a name: `\n` is outside the name alphabet, so `net:intranet:a\n` is refused.
//! The reference's check was a regular-expression search, and in a search `$` also matches just
//! before a final newline, so the reference accepted that identifier (measured; see the crate
//! documentation, deviation 4). A trailing newline in an identifier is a record that was pasted or
//! written by a tool that added one, and a checker that cannot see it is a checker that passes two
//! spellings of one identifier as two identifiers. Which is why the whole-string answer is the one
//! this crate gives, in both directions: `search` and `fullmatch` disagree only on that case.
//!
//! # The role is carried, not bound
//!
//! [`IdVerdict::Canonical`] says which role the identifier carries. The check in [`crate::check`]
//! compares that against the collection the record is in and reports a [`crate::Finding::RoleMismatch`]
//! when they disagree; the reference never compared them (measured: an identifier carrying the
//! `intranet` role passed in a host record). See the crate documentation, deviation 5.

use std::fmt;

/// One of the three segments a grammar is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Segment {
    /// The text before the first `:`.
    Prefix,
    /// The role an intranet identifier carries.
    IntranetRole,
    /// The role a host identifier carries.
    HostRole,
}

impl Segment {
    /// A stable name: `"prefix"`, `"intranet-role"` or `"host-role"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Prefix => "prefix",
            Self::IntranetRole => "intranet-role",
            Self::HostRole => "host-role",
        }
    }
}

impl fmt::Display for Segment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a grammar was refused.
///
/// A grammar that cannot name the identifiers it is meant to name is refused when it is built, not
/// when the first record is checked: an ambiguous grammar would make every finding about it
/// ambiguous too, and a checker cannot report on a rule it could not state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrammarFault {
    /// A segment was empty.
    EmptySegment {
        /// The segment that was empty.
        segment: Segment,
    },
    /// A segment carried a character outside printable ASCII, so it is not a token.
    NotPrintable {
        /// The segment that carried it.
        segment: Segment,
    },
    /// A segment carried `:`, which is the separator, so an identifier built from it could be read
    /// two ways.
    HasSeparator {
        /// The segment that carried it.
        segment: Segment,
    },
    /// The two roles are spelled the same, so an identifier would not say which collection it
    /// belongs to and a role mismatch could not be told from a role match.
    RolesCollide,
}

impl GrammarFault {
    /// A stable code: `"empty_segment"`, `"not_printable"`, `"has_separator"` or `"roles_collide"`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptySegment { .. } => "empty_segment",
            Self::NotPrintable { .. } => "not_printable",
            Self::HasSeparator { .. } => "has_separator",
            Self::RolesCollide => "roles_collide",
        }
    }
}

impl fmt::Display for GrammarFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySegment { segment } => write!(f, "the {segment} is empty"),
            Self::NotPrintable { segment } => write!(
                f,
                "the {segment} carries a character that is not printable ASCII, so it is not a \
                 token"
            ),
            Self::HasSeparator { segment } => write!(
                f,
                "the {segment} carries `:`, which separates the parts of an identifier"
            ),
            Self::RolesCollide => f.write_str(
                "the two roles are spelled the same, so an identifier would not say which \
                 collection it belongs to",
            ),
        }
    }
}

impl std::error::Error for GrammarFault {}

/// Which of the two roles an identifier carries.
///
/// This is the role class, not its spelling: the spelling is the caller's grammar, so a caller that
/// names its roles `network` and `machine` reads `IdRole::Intranet` off a `network` identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IdRole {
    /// The role an intranet record's identifier carries.
    Intranet,
    /// The role a host record's identifier carries.
    Host,
}

impl IdRole {
    /// A stable name: `"intranet"` or `"host"`. A role class, not the caller's spelling of it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Intranet => "intranet",
            Self::Host => "host",
        }
    }
}

impl fmt::Display for IdRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Which part of an identifier fails the grammar.
///
/// The reference's assertion said only that the text did not match, so a reader had to work out
/// which part was wrong from the identifier itself. Naming the part is the whole of the addition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IdFault {
    /// The identifier does not begin with `<prefix>:`.
    Prefix,
    /// The role is neither of the two the grammar declares.
    Role,
    /// The name is not `[a-z0-9][a-z0-9._-]*` over the whole of the remaining text.
    Name,
}

impl IdFault {
    /// A stable code: `"prefix"`, `"role"` or `"name"`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Prefix => "prefix",
            Self::Role => "role",
            Self::Name => "name",
        }
    }
}

impl fmt::Display for IdFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// What [`Grammar::classify`] answered about one identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IdVerdict {
    /// The whole identifier matches the grammar, and it carries this role.
    Canonical {
        /// The role it carries.
        role: IdRole,
    },
    /// The identifier does not match the grammar, because of this part.
    NonCanonical {
        /// The part that failed.
        fault: IdFault,
    },
}

impl IdVerdict {
    /// Whether the identifier is canonical.
    #[must_use]
    pub const fn is_canonical(self) -> bool {
        matches!(self, Self::Canonical { .. })
    }

    /// The role it carries, when it is canonical.
    #[must_use]
    pub const fn role(self) -> Option<IdRole> {
        match self {
            Self::Canonical { role } => Some(role),
            Self::NonCanonical { .. } => None,
        }
    }

    /// The part that failed, when it is not canonical.
    #[must_use]
    pub const fn fault(self) -> Option<IdFault> {
        match self {
            Self::Canonical { .. } => None,
            Self::NonCanonical { fault } => Some(fault),
        }
    }
}

/// The identifier grammar a check reads identifiers under.
///
/// Three segments, all of them the caller's: the prefix, the role an intranet identifier carries,
/// and the role a host identifier carries. Nothing about an estate's vocabulary is compiled in;
/// [`Grammar::neutral`] is a default whose values (`net`, `intranet`, `host`) are words of the
/// problem, not of any deployment.
///
/// ```
/// use placement_check::{Grammar, IdFault, IdRole, IdVerdict};
///
/// let grammar = Grammar::new("net", "intranet", "host")?;
/// assert_eq!(grammar.classify("net:intranet:a"), IdVerdict::Canonical { role: IdRole::Intranet });
/// assert_eq!(
///     grammar.classify("net:intranet:A"),
///     IdVerdict::NonCanonical { fault: IdFault::Name }
/// );
/// # Ok::<(), placement_check::GrammarFault>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grammar {
    prefix: String,
    intranet_role: String,
    host_role: String,
}

impl Grammar {
    /// A grammar with this prefix and these role names.
    ///
    /// # Errors
    ///
    /// [`GrammarFault::EmptySegment`] for an empty prefix or role, [`GrammarFault::HasSeparator`]
    /// for one carrying `:`, [`GrammarFault::NotPrintable`] for one carrying a character outside
    /// printable ASCII, and [`GrammarFault::RolesCollide`] when the two roles are spelled the same.
    pub fn new(
        prefix: impl Into<String>,
        intranet_role: impl Into<String>,
        host_role: impl Into<String>,
    ) -> Result<Self, GrammarFault> {
        let prefix = prefix.into();
        let intranet_role = intranet_role.into();
        let host_role = host_role.into();
        check_segment(Segment::Prefix, &prefix)?;
        check_segment(Segment::IntranetRole, &intranet_role)?;
        check_segment(Segment::HostRole, &host_role)?;
        if intranet_role == host_role {
            return Err(GrammarFault::RolesCollide);
        }
        Ok(Self {
            prefix,
            intranet_role,
            host_role,
        })
    }

    /// The neutral default: prefix `net`, roles `intranet` and `host`.
    ///
    /// Built without going through [`Grammar::new`] so that it cannot fail; a test asserts that the
    /// three literals are a grammar [`Grammar::new`] accepts, so the two cannot drift.
    #[must_use]
    pub fn neutral() -> Self {
        Self {
            prefix: String::from("net"),
            intranet_role: String::from("intranet"),
            host_role: String::from("host"),
        }
    }

    /// The prefix every identifier begins with.
    #[must_use]
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The role an intranet record's identifier carries.
    #[must_use]
    pub fn intranet_role(&self) -> &str {
        &self.intranet_role
    }

    /// The role a host record's identifier carries.
    #[must_use]
    pub fn host_role(&self) -> &str {
        &self.host_role
    }

    /// Classify one identifier against the whole of its text.
    ///
    /// The parts are taken in order: the prefix, then the role, then the name, so the first part
    /// that fails is the one reported. A name that is present but wrong is [`IdFault::Name`], which
    /// includes an empty name and a name with a trailing newline.
    #[must_use]
    pub fn classify(&self, id: &str) -> IdVerdict {
        let Some(rest) = id.strip_prefix(self.prefix.as_str()) else {
            return IdVerdict::NonCanonical {
                fault: IdFault::Prefix,
            };
        };
        let Some(rest) = rest.strip_prefix(':') else {
            return IdVerdict::NonCanonical {
                fault: IdFault::Prefix,
            };
        };
        let (role, name) = match rest.split_once(':') {
            Some((role, name)) => (role, name),
            // No second separator: the role is present and the name is empty, which is a name
            // fault rather than a role one when the role is one the grammar declares.
            None => (rest, ""),
        };
        let role = if role == self.intranet_role {
            IdRole::Intranet
        } else if role == self.host_role {
            IdRole::Host
        } else {
            return IdVerdict::NonCanonical {
                fault: IdFault::Role,
            };
        };
        if !is_name(name) {
            return IdVerdict::NonCanonical {
                fault: IdFault::Name,
            };
        }
        IdVerdict::Canonical { role }
    }
}

/// Accept a grammar segment, or say which rule it broke.
fn check_segment(segment: Segment, text: &str) -> Result<(), GrammarFault> {
    if text.is_empty() {
        return Err(GrammarFault::EmptySegment { segment });
    }
    if text.contains(':') {
        return Err(GrammarFault::HasSeparator { segment });
    }
    if text.bytes().any(|byte| !(0x21..=0x7e).contains(&byte)) {
        return Err(GrammarFault::NotPrintable { segment });
    }
    Ok(())
}

/// Whether the whole of `name` is `[a-z0-9][a-z0-9._-]*`.
fn is_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    match bytes.next() {
        Some(first) if is_name_start(first) => bytes.all(is_name_rest),
        _ => false,
    }
}

/// Whether a byte may begin a name.
fn is_name_start(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit()
}

/// Whether a byte may continue a name.
fn is_name_rest(byte: u8) -> bool {
    is_name_start(byte) || matches!(byte, b'.' | b'_' | b'-')
}
