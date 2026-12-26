//! Signing an envelope, and the only verification this crate trusts.
//!
//! [`HmacSha256`] is the signer this crate ships: a key the caller already holds, HMAC-SHA256 over the
//! canonical bytes, a lowercase hex tag. [`Signer`] and [`Verifier`] are the seams everything else
//! arrives through — a key held in a secret manager, a service that signs on request, a future
//! asymmetric algorithm — and the reason they are two traits rather than one is that the two sides
//! have different failure modes: a signer can fail because it has no key; a verifier fails because the
//! bytes and the tag disagree.
//!
//! # Comparison is constant time, and that is not decoration
//!
//! [`HmacSha256::verify`] recomputes the tag and hands it to `hmac`'s `verify_slice`, which compares
//! in constant time. A `==` on two `[u8; 32]` values short-circuits at the first differing byte and
//! hands an attacker the number of correct leading bytes, which is how an HMAC comparison becomes an
//! oracle. There is a test for it, and the only way to write it is to state the property, not to
//! measure it: a timing test on a shared runner measures the runner.
//!
//! # A record is the envelope and its tag
//!
//! [`Record`] is that pair, and its JSON form is exactly `{"envelope": …, "signature": "…"}` — one
//! line of a feed. Note what the tag covers: the *envelope's canonical bytes*, not the line. A
//! feed reflowed by any tool between here and the verifier still verifies, which is the point of
//! canonicalisation and the reason [`Record::is_canonical_text`] exists separately for a caller that
//! wants the stronger property.

use std::collections::BTreeMap;
use std::fmt;

use canonical_json::Value;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::envelope::{Clock, Envelope, IdSource, Spec, envelope};
use crate::{Error, Event};

/// The digest an envelope is signed with.
///
/// One variant today. It exists as a type because "unknown algorithm" is a refusal the contract names,
/// and a string compared at each call site is how an unknown one gets through.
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
    /// Case is not significant — a configuration file that says `HMAC-SHA256` means the same thing —
    /// but a name that is not this algorithm is refused rather than defaulted to it.
    ///
    /// # Errors
    ///
    /// [`Error::Algorithm`] for any other name.
    pub fn parse(text: &str) -> Result<Self, Error> {
        if text.eq_ignore_ascii_case(Self::HmacSha256.as_str()) {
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

/// An HMAC-SHA256 tag, as the 64 hexadecimal characters that go on the wire.
///
/// Uppercase input is accepted and normalised, because the tag is bytes and case is transport. A tag
/// of the wrong length or alphabet is refused: comparing it would be comparing bytes that cannot be
/// the tag.
#[derive(Clone, PartialEq, Eq)]
pub struct Signature(String);

impl Signature {
    /// Read a tag from its hex form.
    ///
    /// # Errors
    ///
    /// [`Error::Signature`] when the text is not 64 hexadecimal characters.
    pub fn parse(text: &str) -> Result<Self, Error> {
        if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(Error::Signature(text.to_owned()));
        }
        Ok(Self(text.to_ascii_lowercase()))
    }

    /// The tag as it goes on the wire: lowercase hex.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The tag as bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; 32] {
        let mut out = [0_u8; 32];
        let bytes = self.0.as_bytes();
        // `parse` guarantees 64 hex characters, so every pair is a valid byte.
        for (index, slot) in out.iter_mut().enumerate() {
            let high = hex_value(bytes[index * 2]);
            let low = hex_value(bytes[index * 2 + 1]);
            *slot = (high << 4) | low;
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

const fn hex_value(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        _ => byte - b'A' + 10,
    }
}

/// Produces a tag over canonical bytes.
///
/// Implemented outside this crate by anything that can sign without holding a key — a service, a
/// hardware module, a key in a filesystem the operator controls. An implementation that cannot sign
/// returns an error, and the caller delivers nothing: there is no unsigned path through [`Record`].
pub trait Signer {
    /// Which digest this signer produces.
    fn algorithm(&self) -> Algorithm;

    /// Sign the canonical bytes.
    ///
    /// # Errors
    ///
    /// Whatever the implementation cannot do — no key, no service, a refused request.
    fn sign(&self, canonical: &[u8]) -> Result<Signature, Error>;
}

/// Checks a tag against canonical bytes.
///
/// No `algorithm()` here, deliberately: a verifier is asked to check a tag, and the algorithm is the
/// signer's identity. Declaring it on both traits puts two `algorithm` methods on every type that does
/// both, and every call site then has to say which it meant — an ambiguity this crate would be handing
/// to its callers for no gain. A verifier for another algorithm is refused where it is chosen.
pub trait Verifier {
    /// Check the tag.
    ///
    /// # Errors
    ///
    /// [`Error::Mismatch`] when the bytes and the tag disagree; whatever else the implementation
    /// cannot do.
    fn verify(&self, canonical: &[u8], signature: &Signature) -> Result<(), Error>;
}

/// HMAC-SHA256 with a key the caller already holds.
///
/// The key is copied into an owned buffer so the crate can wipe it on drop. That is all the claim
/// covers: a key the caller keeps a copy of is the caller's memory, and no `Drop` here reaches it.
pub struct HmacSha256 {
    key: Vec<u8>,
}

impl HmacSha256 {
    /// Hold a key.
    ///
    /// # Errors
    ///
    /// [`Error::Key`] when the key is empty. HMAC accepts an empty key — it produces a perfectly valid
    /// tag over a key everyone knows — which is exactly why it is refused here: an unset secret must
    /// not look like a working one.
    pub fn new(key: &[u8]) -> Result<Self, Error> {
        if key.is_empty() {
            return Err(Error::Key);
        }
        Ok(Self { key: key.to_vec() })
    }

    fn mac(&self, canonical: &[u8]) -> Result<Hmac<Sha256>, Error> {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).map_err(|_| Error::Key)?;
        mac.update(canonical);
        Ok(mac)
    }
}

impl Drop for HmacSha256 {
    fn drop(&mut self) {
        // Wipe the buffer the crate owns. `Vec::zeroize` would also clear the length and hand the
        // heap bytes to whatever takes the allocation next; the slice is what this crate owns.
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

    fn sign(&self, canonical: &[u8]) -> Result<Signature, Error> {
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
    fn verify(&self, canonical: &[u8], signature: &Signature) -> Result<(), Error> {
        // `verify_slice` compares in constant time; `==` on the tags would not.
        self.mac(canonical)?
            .verify_slice(&signature.to_bytes())
            .map_err(|_| Error::Mismatch)
    }
}

/// An envelope and the tag over it: what a feed line holds and a consumer checks.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    /// The envelope.
    pub envelope: Envelope,
    /// The tag over [`Envelope::canonical`].
    pub signature: Signature,
}

impl Record {
    /// Build, canonicalise and sign an event.
    ///
    /// # Errors
    ///
    /// Any refusal from [`envelope`], [`Envelope::canonical`] (a float or a non-ASCII key in the
    /// payload) or the signer.
    pub fn sign(
        event: &Event,
        spec: &Spec,
        clock: &dyn Clock,
        ids: &dyn IdSource,
        signer: &dyn Signer,
    ) -> Result<Self, Error> {
        let envelope = envelope(event, spec, clock, ids)?;
        let signature = signer.sign(&envelope.canonical()?)?;
        Ok(Self {
            envelope,
            signature,
        })
    }

    /// Check the tag against the envelope's canonical bytes.
    ///
    /// Recomputed from the parsed envelope, not from the text the record arrived in — so a line whose
    /// keys were reordered still verifies, and a line whose *values* were changed does not.
    ///
    /// # Errors
    ///
    /// [`Error::Mismatch`] when the tag does not cover these bytes; [`Error::Canonical`] when the
    /// envelope cannot be canonicalised at all; [`Error::Algorithm`] when the verifier reports an
    /// algorithm this record was not signed with.
    pub fn verify(&self, verifier: &dyn Verifier) -> Result<(), Error> {
        verifier.verify(&self.envelope.canonical()?, &self.signature)
    }

    /// One feed line: `{"envelope": …, "signature": "…"}`, canonical and compact.
    ///
    /// The reference wrote this line with `json.dumps`' default spacing. The spacing is not covered by
    /// the signature and this crate writes the canonical form instead — compact, keys ordered — so a
    /// line is byte-stable as well as verifiable.
    ///
    /// # Errors
    ///
    /// [`Error::Canonical`] when the envelope cannot be canonicalised.
    pub fn to_json(&self) -> Result<String, Error> {
        let mut map = BTreeMap::new();
        map.insert("envelope".to_owned(), self.envelope.to_value());
        map.insert(
            "signature".to_owned(),
            Value::Text(self.signature.as_str().to_owned()),
        );
        canonical_json::canonical_string(&Value::Object(map)).map_err(Error::Canonical)
    }

    /// Read a feed line back, refusing anything that is not exactly one record.
    ///
    /// # Errors
    ///
    /// [`Error::Shape`] when the text is not an object with exactly `envelope` and `signature`;
    /// [`Error::Canonical`] when it is not JSON this rule can parse; [`Error::Canonical`] or
    /// [`Error::Attribute`] from the envelope; [`Error::Signature`] for a malformed tag.
    pub fn from_json(text: &str) -> Result<Self, Error> {
        let value = canonical_json::from_json(text).map_err(Error::Canonical)?;
        let Value::Object(mut map) = value else {
            return Err(Error::Shape("a record is a JSON object"));
        };
        let signature = match map.remove("signature") {
            Some(Value::Text(text)) => Signature::parse(&text)?,
            Some(_) => return Err(Error::Shape("signature is not a string")),
            None => return Err(Error::Shape("a record needs a signature")),
        };
        let envelope = match map.remove("envelope") {
            Some(value) => Envelope::parse(&value)?,
            None => return Err(Error::Shape("a record needs an envelope")),
        };
        if !map.is_empty() {
            return Err(Error::Shape(
                "a record has exactly two fields: envelope and signature",
            ));
        }
        Ok(Self {
            envelope,
            signature,
        })
    }

    /// The canonical text of this record.
    ///
    /// # Errors
    ///
    /// [`Error::Canonical`] when the envelope cannot be canonicalised.
    pub fn canonical_text(&self) -> Result<String, Error> {
        self.to_json()
    }

    /// Whether a line is already this record's canonical text.
    ///
    /// A caller that must know the bytes it received are the bytes that were signed asks this;
    /// [`Record::verify`] alone answers the weaker (and usually wanted) question, "does the tag cover
    /// this content".
    ///
    /// # Errors
    ///
    /// [`Error::Canonical`] when the envelope cannot be canonicalised; [`Error::Shape`] etc. from
    /// parsing.
    pub fn is_canonical_text(&self, text: &str) -> Result<bool, Error> {
        Ok(self.canonical_text()? == text.trim_end_matches('\n'))
    }
}
