//! The payload check: do the bytes still hash to the digest the manifest cites?
//!
//! This module never reads a signature, and [`crate::sign`] never reads a payload. That is the whole design,
//! not an oversight:
//!
//! - The **signature** covers the manifest's canonical bytes. It attests that a named key asserted a
//!   particular document, and nothing more.
//! - The **digest** covers the payload bytes, which live outside the document. Whether they still hash to the
//!   cited address is a property of storage, not of the signer, and a valid signature over a manifest about
//!   bytes that have rotted is a true statement that the evidence is gone.
//!
//! Folding the two together produces one answer for two different faults. A reader told "signature invalid"
//! looks at a key; told "payload digest mismatch" they look at storage, at replication, at what overwrote the
//! bytes. So the codes are distinct and the functions are separate.
//!
//! The reference's procedure for this check is `sha256sum <payload>`, compared by eye with the artifact id.
//! Two things go wrong with that and both are avoided here: the comparison exits early on the first
//! differing byte, so how long it takes depends on how much of the digest is right; and the payload's
//! recorded *size* is silently not part of the comparison at all.
//!
//! ported: artifact-lifecycle.md ("Verification recipes", and "The rule covers documents, not payloads")

use sha2::{Digest, Sha256};

use crate::{Contract, Error, Manifest};

/// The lowercase hex SHA-256 of some bytes -- the form a content address carries.
#[must_use]
pub fn digest_of(payload: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(payload);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

/// Check a payload against the digest and size the manifest records.
///
/// The digest is compared in constant time: [`constant_time_eq`] has no early exit, so the time the check
/// takes says nothing about how many bytes of the digest an attacker got right. A digest comparison that
/// exits on the first mismatch is the classic way a verification oracle leaks its secret one byte at a time.
///
/// Order: the digest first, then the size. A payload that hashes correctly but is a different length is
/// impossible, so a size mismatch after a matching digest means the manifest records a size it did not take
/// from the bytes -- a finding about the producer rather than about storage.
///
/// # Errors
///
/// [`Error::MissingDigest`] when the manifest cites no digest, [`Error::NotContentAddressed`] when the id is
/// not a content address under the contract's rule, [`Error::PayloadDigestMismatch`] when the bytes hash to
/// something else, [`Error::PayloadSizeMismatch`] when the length differs from the recorded size.
pub fn verify(manifest: &Manifest, contract: &Contract, payload: &[u8]) -> Result<(), Error> {
    let claimed = manifest.digest(&contract.address)?;
    let observed = digest_of(payload);
    let claimed_bytes = hex_to_bytes(claimed).ok_or_else(|| {
        Error::NotContentAddressed(format!(
            "{} carries a digest that is not hexadecimal",
            manifest.artifact_id
        ))
    })?;
    // The observed digest is produced by this crate, so it always decodes; the fallback is unreachable and
    // is a refusal rather than a panic.
    let observed_bytes = hex_to_bytes(&observed)
        .ok_or_else(|| Error::Malformed("the computed digest is not hexadecimal".to_owned()))?;
    if !constant_time_eq(&claimed_bytes, &observed_bytes) {
        return Err(Error::PayloadDigestMismatch {
            claimed: claimed.to_owned(),
            observed,
        });
    }
    let observed_size = u64::try_from(payload.len()).unwrap_or(u64::MAX);
    if manifest.size_bytes != observed_size {
        return Err(Error::PayloadSizeMismatch {
            claimed: manifest.size_bytes,
            observed: observed_size,
        });
    }
    Ok(())
}

/// Whether two 32-byte digests are equal, without exiting early.
///
/// Kept here rather than taken from a dependency so the property is visible and testable: every byte is
/// folded into one accumulator and the accumulator is compared once, at the end.
#[must_use]
pub(crate) fn constant_time_eq(left: &[u8; 32], right: &[u8; 32]) -> bool {
    let mut difference = 0_u8;
    for (a, b) in left.iter().zip(right.iter()) {
        difference |= a ^ b;
    }
    difference == 0
}

/// Decode 64 lowercase or uppercase hexadecimal characters into 32 bytes.
///
/// `None` for anything else, including the right length with a character that is not a hex digit: a digest is
/// bytes, and text that is nearly a digest is not a digest.
pub(crate) fn hex_to_bytes(text: &str) -> Option<[u8; 32]> {
    let bytes = text.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0_u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        let high = nibble(bytes[index * 2])?;
        let low = nibble(bytes[index * 2 + 1])?;
        *slot = (high << 4) | low;
    }
    Some(out)
}

const fn nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
