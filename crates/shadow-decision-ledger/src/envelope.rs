//! The envelope a line is filed under: whose event, from where, when, and to which archive.
//!
//! # The archive is resolved, and the resolution is evidence
//!
//! A tenant's own archive wins; a tenant that declares none falls back to the platform's archive and
//! the line says so ([`ArchiveSource::PlatformFallback`]); a deployment where neither declares one
//! files to nothing and the line says *that* ([`ArchiveSource::Unassigned`]). The difference matters
//! after the fact: a line found in a platform archive is one that was written where its tenant did not
//! ask for it, and a reader who cannot tell that from a line written where it belongs cannot answer
//! the question the ledger exists to answer.
//!
//! A prefix that is present but blank is treated as not declared, because a producer that emitted an
//! empty string declared nothing; a prefix that is present and unreadable is refused, because a
//! producer that emitted two words declared something this crate cannot file to.
//!
//! # There is no sink here
//!
//! This crate resolves *where* a line belongs and records that in the line. It opens nothing, creates
//! nothing and writes nothing: the caller takes the prefix and the rendered line and does what its own
//! deployment requires. That is also why the envelope's prefix is opaque - this crate has no opinion
//! about schemes, buckets or mounts, so it cannot be wrong about them.

use crate::Refusal;
use crate::text::{Prefix, Timestamp, Token};

/// Which archive a line was filed to, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveSource {
    /// The tenant's own archive.
    Tenant,
    /// The platform's archive, standing in for a tenant that declared none.
    PlatformFallback,
    /// No archive was declared anywhere, so the line belongs nowhere in particular.
    Unassigned,
}

impl ArchiveSource {
    /// The word the line carries for this archive source.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tenant => "tenant",
            Self::PlatformFallback => "platform_fallback",
            Self::Unassigned => "unassigned",
        }
    }
}

/// Where a line is filed, and whether by right or by fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    prefix: Option<Prefix>,
    source: ArchiveSource,
}

impl Archive {
    /// The tenant's own archive.
    #[must_use]
    pub const fn tenant(prefix: Prefix) -> Self {
        Self {
            prefix: Some(prefix),
            source: ArchiveSource::Tenant,
        }
    }

    /// The platform's archive, standing in for a tenant that declared none.
    #[must_use]
    pub const fn platform_fallback(prefix: Prefix) -> Self {
        Self {
            prefix: Some(prefix),
            source: ArchiveSource::PlatformFallback,
        }
    }

    /// No archive at all.
    #[must_use]
    pub const fn unassigned() -> Self {
        Self {
            prefix: None,
            source: ArchiveSource::Unassigned,
        }
    }

    /// Resolve a line's archive from what the tenant and the platform declared.
    ///
    /// A blank declaration is no declaration. The tenant wins over the platform, and the platform
    /// only ever stands in for a tenant that declared nothing - never for one that declared something
    /// this crate could not read, because that is a refusal rather than a fallback.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedValue`] with `field: "prefix"`, when a prefix that is present is not one
    /// token: it holds whitespace, a control character or a non-ASCII byte, or it is longer than the
    /// bound.
    pub fn resolve(tenant: Option<&str>, platform: Option<&str>) -> Result<Self, Refusal> {
        if let Some(prefix) = declared(tenant) {
            return Ok(Self::tenant(Prefix::parse(prefix)?));
        }
        if let Some(prefix) = declared(platform) {
            return Ok(Self::platform_fallback(Prefix::parse(prefix)?));
        }
        Ok(Self::unassigned())
    }

    /// The prefix this line belongs under, when one was declared.
    #[must_use]
    pub const fn prefix(&self) -> Option<&Prefix> {
        self.prefix.as_ref()
    }

    /// Which archive it is.
    #[must_use]
    pub const fn source(&self) -> ArchiveSource {
        self.source
    }
}

impl Default for Archive {
    fn default() -> Self {
        Self::unassigned()
    }
}

/// A declaration that declares something, or nothing at all.
fn declared(prefix: Option<&str>) -> Option<&str> {
    prefix.filter(|text| !text.trim().is_empty())
}

/// The envelope one line is written under.
///
/// The timestamp and the tenant are not optional: a line that does not say when it was built or whose
/// event it was is not evidence of anything, so there is no constructor that omits them. Everything
/// else is the caller's to declare, and the archive defaults to unassigned, which is the honest answer
/// for a deployment that has declared nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    /// When the line was built, as the caller supplied it.
    pub ts: Timestamp,
    /// The tenant the event belonged to.
    pub tenant_id: Token,
    /// The organization inside the tenant, when the caller declares one.
    pub organization: Option<Token>,
    /// The container the event came from, read from structured metadata and never from message text.
    pub container: Option<Token>,
    /// Where the line is filed.
    pub archive: Archive,
}

impl Envelope {
    /// An envelope for one tenant at one instant.
    #[must_use]
    pub fn new(ts: Timestamp, tenant_id: Token) -> Self {
        Self {
            ts,
            tenant_id,
            organization: None,
            container: None,
            archive: Archive::unassigned(),
        }
    }

    /// The same envelope with an organization.
    #[must_use]
    pub fn with_organization(mut self, organization: Token) -> Self {
        self.organization = Some(organization);
        self
    }

    /// The same envelope with the container the event came from.
    ///
    /// This is the one thing a line takes from an event's envelope, and it is structured metadata -
    /// the name of the container - rather than anything the event said.
    #[must_use]
    pub fn with_container(mut self, container: Token) -> Self {
        self.container = Some(container);
        self
    }

    /// The same envelope filed to this archive.
    #[must_use]
    pub fn with_archive(mut self, archive: Archive) -> Self {
        self.archive = archive;
        self
    }
}
