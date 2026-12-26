//! The identity of a finding.
//!
//! A finding is identified by what it is about and the evidence for it, not by when it was seen:
//!
//! ```text
//! fingerprint = hex(sha256("<source>|<subject>|<evidence>"))
//! ```
//!
//! Three fields, a `|` between them, UTF-8 bytes, the full 32-byte digest, lowercase hex. Nothing
//! else takes part: not the severity, not the kind, not the observed instant, not the ledger state.
//! That is what makes a repeat the same finding - the second time a unit is found inactive, the
//! triple is unchanged, so the digest is unchanged, so the ledger has something to match - and it
//! is also why a finding whose subject embeds a volatile value (a raw timestamp, a byte count)
//! would be a new finding on every run. This crate therefore puts no volatile value in a subject or
//! an evidence string, and says so where those strings are built.
//!
//! The construction is fixed: the digests pinned in `tests/vectors/` were produced by the reference
//! implementation, and a change to the separator, the field order or the encoding would move every
//! one of them, which is the point of pinning them.
//!
//! # The separator is not escaped
//!
//! `|` is allowed inside all three fields, so two different triples can hash to the same input:
//! `("a|b", "c")` and `("a", "b|c")` join to the same text. This is inherited, deliberately: the
//! reference joins the same way, and escaping it here would produce different digests for the same
//! finding, which is worse than the ambiguity. What this crate does instead is keep the parts that
//! are identifiers free of the problem by validating them (see
//! [`Subject`](crate::Subject) and [`UnitDeclaration`](crate::UnitDeclaration)) and keep the parts
//! that are prose (a subject line, an evidence command) honest about being prose.

use std::fmt;

use crate::Refusal;
use crate::sha256;

/// The length of a fingerprint in hex digits.
pub const HEX_LEN: usize = 64;

/// The number of leading hex digits a story label carries.
pub const LABEL_SUFFIX_LEN: usize = 16;

/// The digest that names one finding.
///
/// Compared as text and never normalised: an uppercase digest is refused rather than folded, because
/// a value that came back in a different case is a value that passed through something that rewrote
/// it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fingerprint {
    hex: String,
}

impl Fingerprint {
    /// The fingerprint of one finding, from the three fields it is made of.
    #[must_use]
    pub fn of(source: &str, subject: &str, evidence: &str) -> Self {
        let joined = format!("{source}|{subject}|{evidence}");
        Self {
            hex: sha256::hex(joined.as_bytes()),
        }
    }

    /// Read a fingerprint that was stored.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedFingerprint`] when the text is not exactly [`HEX_LEN`] lowercase hex
    /// digits.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let problem = if text.len() != HEX_LEN {
            Some("a fingerprint is 64 hex digits")
        } else if !text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            Some("a fingerprint is lowercase hex, so only 0-9 and a-f appear in it")
        } else {
            None
        };
        match problem {
            Some(problem) => Err(Refusal::MalformedFingerprint {
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self {
                hex: text.to_owned(),
            }),
        }
    }

    /// The digest as 64 lowercase hex digits.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.hex
    }

    /// The leading digits a story label carries, so a label can be short and still be found again
    /// from the fingerprint.
    #[must_use]
    pub fn label_suffix(&self) -> &str {
        self.hex
            .get(..LABEL_SUFFIX_LEN)
            .unwrap_or(self.hex.as_str())
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex)
    }
}
