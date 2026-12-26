//! Algorithms, tags and the two seams a signature arrives through.
//!
//! [`HmacSha256`] is the implementation this crate ships: a key the caller already holds, HMAC-SHA256 over
//! the canonical bytes, a lowercase hex tag. [`Signer`] and [`Verifier`] are the seams everything else
//! arrives through — an asymmetric algorithm, a key held in a custody service, a signing service that never
//! releases material — and they are two traits because the two sides fail differently: a signer can fail
//! because it has no key, a verifier fails because the bytes and the tag disagree.
//!
//! Comparison goes through `hmac`'s `verify_slice`, which is constant time. A `==` on two tags
//! short-circuits at the first differing byte and hands an attacker the number of correct leading bytes.

use std::fmt;

use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::Error;

/// The digest a context is signed with.
///
/// One variant today. It exists as a type because "unknown algorithm" is a refusal the contract names, and a
/// string compared at each call site is how an unknown one gets through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    /// HMAC-SHA256, hex-encoded.
    HmacSha256,
}

impl Algorithm {
    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HmacSha256 => "hmac-sha256",
        }
    }

    /// Read the wire spelling, refusing anything this crate does not implement.
    ///
    /// # Errors
    ///
    /// [`Error::Algorithm`] for any other name.
    pub fn parse(text: &str) -> Result<Self, Error> {
        if text.trim().eq_ignore_ascii_case(Self::HmacSha256.as_str()) {
            Ok(Self::HmacSha256)
        } else {
            Err(Error::Algorithm(text.to_owned()))
        }
    }
}

impl fmt::Display for Algorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A tag, as the 64 hexadecimal characters that go on the wire.
#[derive(Clone, PartialEq, Eq)]
pub struct Signature(String);

impl Signature {
    /// Read a tag from its hex form. Uppercase is accepted and normalised: the tag is bytes, case is
    /// transport.
    ///
    /// # Errors
    ///
    /// [`Error::BadSignature`] when the text is not 64 hexadecimal characters.
    pub fn parse(text: &str) -> Result<Self, Error> {
        if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(Error::BadSignature(format!(
                "the signature is not 64 hexadecimal characters: {text:?}"
            )));
        }
        Ok(Self(text.to_ascii_lowercase()))
    }

    /// The tag as it goes on the wire.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The tag as bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; 32] {
        let mut out = [0_u8; 32];
        let bytes = self.0.as_bytes();
        for (index, slot) in out.iter_mut().enumerate() {
            *slot = (nibble(bytes[index * 2]) << 4) | nibble(bytes[index * 2 + 1]);
        }
        out
    }
}

impl fmt::Debug for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Signature").field(&self.0).finish()
    }
}

impl fmt::Display for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

const fn nibble(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        _ => byte - b'A' + 10,
    }
}

/// Produces a tag over canonical bytes.
///
/// Implemented outside this crate by anything that can sign without releasing a key.
pub trait Signer {
    /// Which digest this signer produces.
    fn algorithm(&self) -> Algorithm;

    /// Sign the canonical bytes for a key identifier.
    ///
    /// The key id is passed through so a custody service can choose the key; an HMAC signer that holds one
    /// key ignores it, and says so.
    ///
    /// # Errors
    ///
    /// Whatever the implementation cannot do — no key, no service, a refused request.
    fn sign(&self, key_id: &str, canonical: &[u8]) -> Result<Signature, Error>;
}

/// Checks a tag against canonical bytes.
pub trait Verifier {
    /// Which digest this verifier checks.
    fn algorithm(&self) -> Algorithm;

    /// Check the tag for a key identifier.
    ///
    /// # Errors
    ///
    /// [`Error::BadSignature`] when the bytes and the tag disagree; whatever else the implementation cannot
    /// do.
    fn verify(&self, key_id: &str, canonical: &[u8], signature: &Signature) -> Result<(), Error>;
}

/// HMAC-SHA256 with a key the caller already holds.
///
/// The key is copied into an owned buffer so the crate can wipe it on drop. That is all the claim covers: a
/// key the caller keeps a copy of is the caller's memory.
pub struct HmacSha256 {
    key: Vec<u8>,
}

impl HmacSha256 {
    /// Hold a key.
    ///
    /// # Errors
    ///
    /// [`Error::MissingKey`] when the key is empty. HMAC accepts an empty key and produces a perfectly valid
    /// tag over a key everyone knows, which is exactly why it is refused: an unset secret must not look like
    /// a working one.
    pub fn new(key: &[u8]) -> Result<Self, Error> {
        if key.is_empty() {
            return Err(Error::MissingKey);
        }
        Ok(Self { key: key.to_vec() })
    }

    fn mac(&self, canonical: &[u8]) -> Result<Hmac<Sha256>, Error> {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).map_err(|_| Error::MissingKey)?;
        mac.update(canonical);
        Ok(mac)
    }
}

impl Drop for HmacSha256 {
    fn drop(&mut self) {
        // Wipe the slice this crate owns; `Vec::zeroize` would also clear the length.
        self.key.as_mut_slice().fill(0);
    }
}

impl fmt::Debug for HmacSha256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HmacSha256(<key redacted>)")
    }
}

impl Signer for HmacSha256 {
    fn algorithm(&self) -> Algorithm {
        Algorithm::HmacSha256
    }

    fn sign(&self, _key_id: &str, canonical: &[u8]) -> Result<Signature, Error> {
        let tag = self.mac(canonical)?.finalize().into_bytes();
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut hex = String::with_capacity(64);
        for byte in tag {
            hex.push(char::from(HEX[usize::from(byte >> 4)]));
            hex.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
        Signature::parse(&hex)
    }
}

impl Verifier for HmacSha256 {
    fn algorithm(&self) -> Algorithm {
        Algorithm::HmacSha256
    }

    fn verify(&self, _key_id: &str, canonical: &[u8], signature: &Signature) -> Result<(), Error> {
        self.mac(canonical)?
            .verify_slice(&signature.to_bytes())
            .map_err(|_| Error::BadSignature("the signature does not cover these bytes".to_owned()))
    }
}
