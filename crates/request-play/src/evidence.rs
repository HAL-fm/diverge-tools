//! Evidence a request carries, and evidence an answer or bid cites.

use crate::role::RoleId;

/// The shortest digest this crate accepts, in characters.
pub const MIN_DIGEST_CHARS: usize = 16;

/// The longest digest this crate accepts, in characters.
pub const MAX_DIGEST_CHARS: usize = 128;

/// A citation: the subject it is about, and the content address of what it cites.
///
/// The digest is a content address, not a label: it is lowercase hexadecimal, between
/// [`MIN_DIGEST_CHARS`] and [`MAX_DIGEST_CHARS`] characters. A request whose evidence is a claim
/// rather than a citation is refused when the request is built.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Evidence {
    /// The subject this evidence is about.
    pub subject: RoleId,
    /// The content address of the evidence itself.
    pub digest: String,
}

impl Evidence {
    /// Evidence about `subject`, at `digest`.
    ///
    /// The digest is checked when the request that carries it is built, so a malformed digest is
    /// refused with the request rather than at the point of citation.
    #[must_use]
    pub fn new(subject: RoleId, digest: impl Into<String>) -> Self {
        Self {
            subject,
            digest: digest.into(),
        }
    }

    /// What is wrong with this citation's digest, or `None` when it is a content address.
    pub(crate) fn problem(&self) -> Option<&'static str> {
        let digest = self.digest.as_str();
        if digest.len() < MIN_DIGEST_CHARS {
            return Some("the digest is shorter than a content address");
        }
        if digest.len() > MAX_DIGEST_CHARS {
            return Some("the digest is longer than a content address");
        }
        if !digest
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        {
            return Some("the digest is not lowercase hexadecimal");
        }
        None
    }
}
