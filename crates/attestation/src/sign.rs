//! Algorithms, tags, the signature block, and the two seams a signature arrives through.
//!
//! The signature block is published **beside** the record, never inside it: a signature inside the bytes it
//! signs is a contradiction. The block declares what it covers (`signed_what`), so a verifier reconstructs
//! the same bytes instead of guessing at them.

use std::collections::BTreeMap;
use std::fmt;

use canonical_json::Value;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::{Activity, Error};

/// The digest a record is signed with.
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

/// A tag, as 64 hexadecimal characters.
#[derive(Clone, PartialEq, Eq)]
pub struct Signature(String);

impl Signature {
    /// Read a tag, normalising case: the tag is bytes, case is transport.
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
pub trait Signer {
    /// Which digest this signer produces.
    fn algorithm(&self) -> Algorithm;

    /// Sign the canonical bytes for a key identifier.
    ///
    /// # Errors
    ///
    /// Whatever the implementation cannot do.
    fn sign(&self, key_id: &str, canonical: &[u8]) -> Result<Signature, Error>;
}

/// Checks a tag against canonical bytes.
///
/// No `algorithm()` here: a verifier is asked to check a tag, and the algorithm is the signer's identity.
pub trait Verifier {
    /// Check the tag for a key identifier.
    ///
    /// # Errors
    ///
    /// [`Error::BadSignature`] when the bytes and the tag disagree.
    fn verify(&self, key_id: &str, canonical: &[u8], signature: &Signature) -> Result<(), Error>;
}

/// HMAC-SHA256 with a key the caller holds.
pub struct HmacSha256 {
    key: Vec<u8>,
}

impl HmacSha256 {
    /// Hold a key.
    ///
    /// # Errors
    ///
    /// [`Error::MissingKey`] when the key is empty.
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
    fn verify(&self, _key_id: &str, canonical: &[u8], signature: &Signature) -> Result<(), Error> {
        self.mac(canonical)?
            .verify_slice(&signature.to_bytes())
            .map_err(|_| Error::BadSignature("the signature does not cover these bytes".to_owned()))
    }
}

/// The block published beside an activity.
///
/// The reference's `type` was a custody backend's name; here it is the algorithm, because the backend is the
/// [`Signer`]'s business and the algorithm is what a verifier has to agree about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureBlock {
    /// Which key signed it.
    pub key_id: String,
    /// The tag.
    pub value: Signature,
    /// What the signature covers.
    pub signed_what: String,
    /// Which version of the key signed it, when the custody backend keeps versions.
    pub key_version: Option<u32>,
    /// The digest, parsed from the block's `type`.
    pub algorithm: Algorithm,
}

impl SignatureBlock {
    /// Build a block.
    #[must_use]
    pub fn new(
        key_id: impl Into<String>,
        value: Signature,
        scope: impl Into<String>,
        algorithm: Algorithm,
    ) -> Self {
        Self {
            key_id: key_id.into(),
            value,
            signed_what: scope.into(),
            key_version: None,
            algorithm,
        }
    }

    /// Carry a key version.
    #[must_use]
    pub fn with_key_version(mut self, version: u32) -> Self {
        self.key_version = Some(version);
        self
    }

    /// The block as a JSON value.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut map: BTreeMap<String, Value> = BTreeMap::new();
        map.insert(
            "type".to_owned(),
            Value::Text(self.algorithm.as_str().to_owned()),
        );
        map.insert("key_id".to_owned(), Value::Text(self.key_id.clone()));
        map.insert(
            "value".to_owned(),
            Value::Text(self.value.as_str().to_owned()),
        );
        map.insert(
            "signed_what".to_owned(),
            Value::Text(self.signed_what.clone()),
        );
        if let Some(version) = self.key_version {
            map.insert("key_version".to_owned(), Value::Integer(i64::from(version)));
        }
        Value::Object(map)
    }

    /// Read a block, refusing anything it does not model.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] for a missing or wrongly typed field, [`Error::Algorithm`] for an unknown `type`,
    /// [`Error::BadSignature`] for a malformed tag.
    pub fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::Malformed(
                "the signature block is not an object".to_owned(),
            ));
        };
        let text = |name: &str| -> Result<String, Error> {
            match map.get(name) {
                Some(Value::Text(text)) => Ok(text.clone()),
                Some(_) => Err(Error::Malformed(format!("{name} is not a string"))),
                None => Err(Error::Malformed(format!("{name} is missing"))),
            }
        };
        let algorithm = Algorithm::parse(&text("type")?)?;
        let key_version = match map.get("key_version") {
            None => None,
            Some(Value::Integer(version)) => Some(
                u32::try_from(*version)
                    .map_err(|_| Error::Malformed("key_version is out of range".to_owned()))?,
            ),
            Some(_) => return Err(Error::Malformed("key_version is not an integer".to_owned())),
        };
        Ok(Self {
            key_id: text("key_id")?,
            value: Signature::parse(&text("value")?)?,
            signed_what: text("signed_what")?,
            key_version,
            algorithm,
        })
    }
}

/// What a deployment expects of a signature.
#[derive(Debug, Clone)]
pub struct Policy<'a> {
    /// The scope this deployment accepts.
    pub scope: &'a str,
    /// The algorithm it configured.
    pub algorithm: Algorithm,
}

impl<'a> Policy<'a> {
    /// A policy.
    #[must_use]
    pub fn new(scope: &'a str, algorithm: Algorithm) -> Self {
        Self { scope, algorithm }
    }
}

/// Sign an activity, returning the block to publish beside it.
///
/// # Errors
///
/// [`Error::MissingKey`] from the signer, or [`Error::Malformed`] when the record cannot be canonicalised.
pub fn sign(
    activity: &Activity,
    signer: &dyn Signer,
    key_id: &str,
    scope: &str,
) -> Result<SignatureBlock, Error> {
    if key_id.trim().is_empty() {
        return Err(Error::Malformed("the key id is empty".to_owned()));
    }
    let value = signer.sign(key_id, &activity.canonical()?)?;
    Ok(SignatureBlock::new(
        key_id,
        value,
        scope,
        signer.algorithm(),
    ))
}

/// Verify a record against the block published beside it.
///
/// The record is validated before the signature is checked: a malformed record is refused for what it is,
/// rather than reported as a signature failure that sends a reader looking at the key.
///
/// # Errors
///
/// [`Error::UnknownScope`] when the block declares another scope, [`Error::Algorithm`] when it names another
/// algorithm, any refusal from [`Activity::validate`], or [`Error::BadSignature`].
pub fn verify(
    activity: &Activity,
    block: &SignatureBlock,
    verifier: &dyn Verifier,
    policy: &Policy<'_>,
    vocabulary: &crate::Vocabulary,
) -> Result<(), Error> {
    if block.signed_what != policy.scope {
        return Err(Error::UnknownScope(block.signed_what.clone()));
    }
    if block.algorithm != policy.algorithm {
        return Err(Error::Algorithm(block.algorithm.to_string()));
    }
    activity.validate(vocabulary)?;
    if block.key_id.trim().is_empty() {
        return Err(Error::BadSignature("the key id is empty".to_owned()));
    }
    verifier.verify(&block.key_id, &activity.canonical()?, &block.value)
}
