//! Algorithms, tags, the signature block, and the two seams a signature arrives through.
//!
//! The signature block is published **beside** the manifest, never inside the bytes it covers: a signature
//! inside what it signs is a contradiction. The block declares what it covers (`signed_what`), so a verifier
//! reconstructs the same bytes instead of guessing at them -- a signature whose scope a reader must guess is
//! decoration.
//!
//! Two seams, and no implementation that reaches outside the process: [`Signer`] and [`Verifier`] are declared
//! here, a deployment wires in its own custody backend, and [`HmacSha256`] is a local implementation for
//! tests and for deployments that hold a symmetric key deliberately. Nothing in this crate reads an
//! environment variable, opens a socket, or asks a secret manager for anything.
//!
//! # Constant time
//!
//! The comparison runs through the MAC's own `verify_slice`, which folds the whole tag before answering. There
//! is no early-exit byte compare anywhere on the verification path: a check that returns on the first
//! differing byte tells an attacker how much of a forged tag was right, one byte at a time.

use std::collections::BTreeMap;
use std::fmt;

use canonical_json::Value;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::{Contract, Error, Manifest};

/// The digest a manifest is signed with.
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
    /// The refusal is the point: an unknown algorithm must never fall back to the one that is implemented,
    /// because that is how a signature over `none` gets taken for a signature over a digest.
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

/// A tag, held as both its wire text and its bytes, so verification never decodes twice.
#[derive(Clone, PartialEq, Eq)]
pub struct Signature {
    text: String,
    bytes: [u8; 32],
}

impl Signature {
    /// Read a tag, normalising case: the tag is bytes, case is transport.
    ///
    /// # Errors
    ///
    /// [`Error::BadSignature`] when the text is not 64 hexadecimal characters.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let bytes = crate::payload::hex_to_bytes(text).ok_or_else(|| {
            Error::BadSignature(format!(
                "the signature is not 64 hexadecimal characters: {text:?}"
            ))
        })?;
        Ok(Self {
            text: text.to_ascii_lowercase(),
            bytes,
        })
    }

    /// The tag as it goes on the wire.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The tag as bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; 32] {
        self.bytes
    }
}

impl fmt::Debug for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Signature").field(&self.text).finish()
    }
}

impl fmt::Display for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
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
/// No `algorithm()` here: a verifier is asked to check a tag, and the algorithm is the signer's identity and
/// the policy's decision.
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
    /// [`Error::MissingKey`] when the key is empty: zero-length HMAC keys are accepted by the primitive and
    /// mean nothing.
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
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let tag = self.mac(canonical)?.finalize().into_bytes();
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

/// The block published beside a manifest.
///
/// `type` is the algorithm the tag was produced with, not the name of a custody backend: the backend is the
/// [`Signer`]'s business, and the algorithm is what a verifier has to agree about.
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

    /// The block as a JSON value, so it can be stored beside the manifest.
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
///
/// `key_id` is the key a *document-embedded* signature is checked against: the reference records no key in
/// the manifest, because its signer derives one from an audit entry, so which key was used is the verifier's
/// decision rather than the document's claim.
#[derive(Debug, Clone)]
pub struct Policy<'a> {
    /// The scope this deployment accepts.
    pub scope: &'a str,
    /// The algorithm it configured.
    pub algorithm: Algorithm,
    /// The key id a published signature is checked against.
    pub key_id: &'a str,
}

impl<'a> Policy<'a> {
    /// A policy.
    #[must_use]
    pub fn new(scope: &'a str, algorithm: Algorithm, key_id: &'a str) -> Self {
        Self {
            scope,
            algorithm,
            key_id,
        }
    }
}

/// Sign a manifest, returning the block to publish beside it.
///
/// # Errors
///
/// [`Error::Malformed`] when the key id is empty or the manifest cannot be canonicalised, or
/// [`Error::MissingKey`] from the signer.
pub fn sign(
    manifest: &Manifest,
    signer: &dyn Signer,
    key_id: &str,
    scope: &str,
) -> Result<SignatureBlock, Error> {
    if key_id.trim().is_empty() {
        return Err(Error::Malformed("the key id is empty".to_owned()));
    }
    let value = signer.sign(key_id, &manifest.canonical()?)?;
    Ok(SignatureBlock::new(
        key_id,
        value,
        scope,
        signer.algorithm(),
    ))
}

/// Verify a manifest against the block published beside it.
///
/// The manifest is validated before the signature is checked, because a malformed manifest should be refused
/// for what it is rather than reported as a signature failure that sends a reader looking at a key. The
/// payload is not read here at all -- [`crate::payload::verify`] is the other half.
///
/// # Errors
///
/// [`Error::UnknownScope`] when the block declares another scope, [`Error::Algorithm`] when it names another
/// algorithm, any refusal from [`Manifest::validate`], [`Error::BadSignature`] for an empty key id or a tag
/// that does not cover the bytes.
pub fn verify(
    manifest: &Manifest,
    block: &SignatureBlock,
    verifier: &dyn Verifier,
    policy: &Policy<'_>,
    contract: &Contract,
) -> Result<(), Error> {
    if block.signed_what != policy.scope {
        return Err(Error::UnknownScope(block.signed_what.clone()));
    }
    if block.algorithm != policy.algorithm {
        return Err(Error::Algorithm(block.algorithm.to_string()));
    }
    manifest.validate(contract)?;
    if block.key_id.trim().is_empty() {
        return Err(Error::BadSignature("the key id is empty".to_owned()));
    }
    verifier.verify(&block.key_id, &manifest.canonical()?, &block.value)
}

/// Verify the signature the manifest document itself publishes, in `storage.signed_manifest`.
///
/// This is the shape the reference actually ships -- the tag inside the document, its scope in
/// `storage.signed_what` -- and it is safe for the reason the canonical rule exists: the signature field is
/// excluded from the canonical bytes, so a document that carries its own tag reproduces the bytes that tag
/// covers.
///
/// # Errors
///
/// [`Error::MissingSignature`] when the document publishes none, [`Error::UnknownScope`] when `signed_what`
/// is not the policy's scope, any refusal from [`Manifest::validate`], or [`Error::BadSignature`].
pub fn verify_published(
    manifest: &Manifest,
    verifier: &dyn Verifier,
    policy: &Policy<'_>,
    contract: &Contract,
) -> Result<(), Error> {
    let published = manifest.published_signature()?;
    match manifest.storage.signed_what.as_deref() {
        Some(scope) if scope == policy.scope => {}
        Some(scope) => return Err(Error::UnknownScope(scope.to_owned())),
        None => {
            return Err(Error::SchemaViolation(
                "the manifest publishes a signature without declaring what it covers".to_owned(),
            ));
        }
    }
    manifest.validate(contract)?;
    if policy.key_id.trim().is_empty() {
        return Err(Error::BadSignature("the policy names no key".to_owned()));
    }
    let signature = Signature::parse(published)?;
    verifier.verify(policy.key_id, &manifest.canonical()?, &signature)
}
