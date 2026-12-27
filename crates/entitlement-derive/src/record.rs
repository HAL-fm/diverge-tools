//! A participant record as this crate needs it, and the two questions asked of one.
//!
//! The record is typed. The reference reads a dictionary and coerces each field as it uses it
//! (`str(rec.get(...))`, `lines 111-117 and 141`), so a bare string where a list belongs is iterated
//! as characters - `"words"` becomes the five lanes `w`, `o`, `r`, `d`, `s` - and a runtime given as
//! a list is flattened into text that can then match a marker. Here a list is a list and a string is
//! a string, so neither can be spelled; what is left is the malformation the types cannot exclude,
//! an empty name in a list, and that is refused.

use crate::policy::Policy;
use crate::{Refusal, require};

/// The kind a record has when it does not declare one.
pub const DEFAULT_KIND: &str = "agent";

/// One participant record.
///
/// Absent means absent: an optional field that is `None` is not the same as a field set to the empty
/// string, and the empty string is refused rather than read as absence.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Record {
    participant: Option<String>,
    kind: Option<String>,
    status: Option<String>,
    roles: Vec<String>,
    grants: Vec<String>,
    profiles: Vec<String>,
    runtime: Option<String>,
}

impl Record {
    /// A record for one raw identifier.
    ///
    /// The identifier is raw: [`Policy::identity`](crate::Policy::identity) turns it into the
    /// participant name a plan reports.
    #[must_use]
    pub fn new(identifier: impl Into<String>) -> Self {
        Self {
            participant: Some(identifier.into()),
            ..Self::default()
        }
    }

    /// A record with no identifier.
    ///
    /// A record read from a file that lost its identifier still holds grants and a runtime. It
    /// cannot be entitled to anything, because an allowlist is a list of names; the derivation
    /// reports it as [`Finding::UnidentifiableRecord`](crate::Finding::UnidentifiableRecord).
    #[must_use]
    pub fn anonymous() -> Self {
        Self::default()
    }

    /// Declare the record's kind.
    #[must_use]
    pub fn with_kind(mut self, kind: impl Into<String>) -> Self {
        self.kind = Some(kind.into());
        self
    }

    /// Declare the record's status.
    #[must_use]
    pub fn with_status(mut self, status: impl Into<String>) -> Self {
        self.status = Some(status.into());
        self
    }

    /// Declare the roles the record holds.
    #[must_use]
    pub fn with_roles<I, S>(mut self, roles: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.roles = roles.into_iter().map(Into::into).collect();
        self
    }

    /// Declare the grants the record holds, in the order the record lists them.
    ///
    /// Order is significant here and only here: the first grant that matches decides, which is the
    /// reference's rule (lines 118-134). A record whose grants are the same set in another order
    /// therefore derives what that order says, and the derivation reports the grant that decided.
    #[must_use]
    pub fn with_grants<I, S>(mut self, grants: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.grants = grants.into_iter().map(Into::into).collect();
        self
    }

    /// Declare the record's explicit profile list.
    ///
    /// An empty list is not a declaration: it falls through to the grants, which is the reference's
    /// truthiness test (line 114).
    #[must_use]
    pub fn with_profiles<I, S>(mut self, profiles: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.profiles = profiles.into_iter().map(Into::into).collect();
        self
    }

    /// Declare the runtime line the record reports.
    #[must_use]
    pub fn with_runtime(mut self, runtime: impl Into<String>) -> Self {
        self.runtime = Some(runtime.into());
        self
    }

    /// The raw identifier, when the record has one.
    #[must_use]
    pub fn participant(&self) -> Option<&str> {
        self.participant.as_deref()
    }

    /// The declared kind, when the record has one.
    #[must_use]
    pub fn kind(&self) -> Option<&str> {
        self.kind.as_deref()
    }

    /// The declared status, when the record has one.
    #[must_use]
    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// The roles the record holds.
    #[must_use]
    pub fn roles(&self) -> &[String] {
        &self.roles
    }

    /// The grants the record holds, in declared order.
    #[must_use]
    pub fn grants(&self) -> &[String] {
        &self.grants
    }

    /// The explicit profile list.
    #[must_use]
    pub fn profiles(&self) -> &[String] {
        &self.profiles
    }

    /// The runtime line, when the record reports one.
    #[must_use]
    pub fn runtime(&self) -> Option<&str> {
        self.runtime.as_deref()
    }

    /// Whether the record is archived or retired, and so outside the derivation.
    ///
    /// The status is compared case-insensitively and exactly: `retired` and `Retired` are retired,
    /// `retired ` - with the trailing space a hand-edited file leaves behind - is not. That is the
    /// reference's test (line 155), kept as it is because trimming would make two different statuses
    /// the same one without saying so.
    #[must_use]
    pub fn is_inactive(&self) -> bool {
        self.status.as_deref().is_some_and(|status| {
            status.eq_ignore_ascii_case("archived") || status.eq_ignore_ascii_case("retired")
        })
    }
}

/// Refuse a malformed record: an empty field where a value was given.
///
/// A field that is absent is absent and is not refused; a field that is present and empty is a
/// mistake in the record and is named.
///
/// # Errors
///
/// [`Refusal::EmptyField`] for an empty role, grant, profile, kind, status or runtime, which is a
/// malformed record rather than an absent field.
pub fn validate(record: &Record) -> Result<(), Refusal> {
    for (field, value) in [
        ("kind", record.kind.as_deref()),
        ("status", record.status.as_deref()),
        ("runtime", record.runtime.as_deref()),
    ] {
        if let Some(value) = value {
            require(field, value)?;
        }
    }
    for (field, values) in [
        ("role", &record.roles),
        ("grant", &record.grants),
        ("profile", &record.profiles),
    ] {
        for value in values {
            require(field, value)?;
        }
    }
    Ok(())
}

/// Whether a record reports a runtime that means it consumes inference.
///
/// The markers are policy data, stored lowercased, and matched as a case-insensitive substring of
/// the record's runtime line. A record with no runtime consumes nothing, and a policy with no markers
/// answers `false` for every record.
#[must_use]
pub fn consumes_inference(record: &Record, policy: &Policy) -> bool {
    let Some(runtime) = record.runtime.as_deref() else {
        return false;
    };
    let runtime = runtime.to_ascii_lowercase();
    policy
        .runtime_markers()
        .iter()
        .any(|marker| runtime.contains(marker.as_str()))
}

/// Whether the record set the caller handed over is the whole record set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Coverage {
    /// Every record the caller holds is in the list.
    #[default]
    Complete,
    /// At least one record could not be read, so the list is not the whole record set.
    ///
    /// A union over a partial set is answered, because a union can only add. A prune over one is
    /// refused ([`Refusal::IncompleteRecords`]), because a prune would revoke the access of a
    /// participant whose record was never read.
    Partial,
}
