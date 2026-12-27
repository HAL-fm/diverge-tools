//! The public keys a deployment honours, and the configuration errors a bad key set raises.
//!
//! A commission is signed by a key the deployment holds half of. During a rotation both the old and
//! the new public key are honoured, so no live delegation is refused merely because the signer
//! moved. The key set is caller-supplied data, validated once here.
//!
//! A configured key that is not base64, or that does not decode to the 32 bytes this crate's
//! algorithm takes, is a [`ConfigError`] and not a silently skipped entry: a typo in a key list must
//! never turn into "that signer is not recognised", which reads as a valid signature from somebody
//! else. An empty key set is allowed to be constructed and verifies nothing; every verification is
//! then [`Refusal::Unsigned`](crate::Refusal::Unsigned), which is what the reference did with no
//! configured keys.
//!
//! The scheme prefix is the caller's. The reference hardcodes a prefix that names the secrets
//! manager holding the signing key; that name is deployment vocabulary and does not appear here.
//! A deployment either configures the prefix it accepts, or strips it in its adapter and hands this
//! crate raw base64.

use std::fmt;

use crate::base64;

/// A public key, as the 32 bytes the algorithm in use takes.
///
/// The length is fixed at construction, so a [`Verifier`](crate::Verifier) never has to check a
/// key's shape and no key is ever sliced to size.
#[derive(Clone, PartialEq, Eq)]
pub struct PublicKey {
    bytes: [u8; 32],
}

impl PublicKey {
    /// Hold key material that is already 32 bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self { bytes }
    }

    /// Read a key from its base64 form.
    ///
    /// # Errors
    ///
    /// [`ConfigError::KeyEncoding`] when the text is not canonical standard base64, and
    /// [`ConfigError::KeyLength`] when it decodes to anything other than 32 bytes.
    pub fn from_base64(text: &str) -> Result<Self, ConfigError> {
        let bytes = base64::decode(text).ok_or(ConfigError::KeyEncoding)?;
        let length = bytes.len();
        let array: [u8; 32] = bytes
            .try_into()
            .map_err(|_| ConfigError::KeyLength { bytes: length })?;
        Ok(Self { bytes: array })
    }

    /// The key material.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.bytes
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PublicKey(")?;
        for byte in self.bytes {
            write!(f, "{byte:02x}")?;
        }
        f.write_str(")")
    }
}

/// The public keys honoured during a rotation.
///
/// Order carries no meaning: a signature is checked against every key, and the set is compared by
/// its contents. Two rings holding the same keys are the same ring.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyRing {
    keys: Vec<PublicKey>,
}

impl KeyRing {
    /// A ring with no keys. Every verification against it is `false`.
    #[must_use]
    pub const fn empty() -> Self {
        Self { keys: Vec::new() }
    }

    /// Read every configured key, refusing the whole configuration on the first bad entry.
    ///
    /// A blank entry is a configuration error rather than something to skip: the reference filtered
    /// blanks out, which turns a trailing separator into a key set that silently means something
    /// other than what was written. That is gotcha 7 of this crate.
    ///
    /// # Errors
    ///
    /// [`ConfigError::KeyEncoding`] or [`ConfigError::KeyLength`] for the first entry that is not a
    /// base64-encoded 32-byte key.
    pub fn new<S: AsRef<str>>(keys: impl IntoIterator<Item = S>) -> Result<Self, ConfigError> {
        let mut decoded = Vec::new();
        for key in keys {
            decoded.push(PublicKey::from_base64(key.as_ref().trim())?);
        }
        Ok(Self { keys: decoded })
    }

    /// The keys, in configured order. A caller observes the order it supplied; verification does not
    /// depend on it.
    #[must_use]
    pub fn keys(&self) -> &[PublicKey] {
        &self.keys
    }

    /// How many keys the ring honours.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether the ring honours no key at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// How a signature arrives on the wire.
///
/// [`SignatureScheme::raw`] means the adapter already removed any scheme prefix and the signature is
/// base64 from its first character. [`SignatureScheme::prefixed`] means the crate accepts exactly
/// one deployment prefix and strips it before decoding. There is no default: which prefix a
/// deployment uses is the deployment's fact, not this crate's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureScheme {
    prefix: Option<String>,
}

impl SignatureScheme {
    /// The signature is base64 and nothing else.
    #[must_use]
    pub const fn raw() -> Self {
        Self { prefix: None }
    }

    /// The signature is base64 after this exact prefix.
    ///
    /// # Errors
    ///
    /// [`ConfigError::SignaturePrefixEmpty`] when the prefix is empty. An empty prefix is
    /// [`SignatureScheme::raw`] spelled in a way that hides the decision.
    pub fn prefixed(prefix: impl Into<String>) -> Result<Self, ConfigError> {
        let prefix = prefix.into();
        if prefix.is_empty() {
            return Err(ConfigError::SignaturePrefixEmpty);
        }
        Ok(Self {
            prefix: Some(prefix),
        })
    }

    /// The base64 body of a signature, or `None` when the configured prefix is absent or wrong.
    #[must_use]
    pub fn body<'a>(&self, signature: &'a str) -> Option<&'a str> {
        match &self.prefix {
            Some(prefix) => signature.strip_prefix(prefix.as_str()),
            None => Some(signature),
        }
    }

    /// The configured prefix, when there is one.
    #[must_use]
    pub fn prefix(&self) -> Option<&str> {
        self.prefix.as_deref()
    }
}

/// Something a caller configured that this crate cannot accept.
///
/// Every variant is raised at construction, before any decision is taken. A configuration error is
/// not a refusal: a refusal answers a caller's request, and a configuration error says the
/// deployment is not in a state where a request can be answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// A configured key is not canonical standard base64.
    KeyEncoding,
    /// A configured key does not decode to 32 bytes.
    KeyLength {
        /// How many bytes the entry decoded to.
        bytes: usize,
    },
    /// A signature scheme was configured with an empty prefix.
    SignaturePrefixEmpty,
    /// A group vocabulary was configured with an empty prefix.
    GroupPrefixEmpty,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeyEncoding => f.write_str("a configured key is not canonical base64"),
            Self::KeyLength { bytes } => {
                write!(f, "a configured key is {bytes} bytes, not 32")
            }
            Self::SignaturePrefixEmpty => {
                f.write_str("a signature scheme was configured with an empty prefix")
            }
            Self::GroupPrefixEmpty => {
                f.write_str("a group vocabulary was configured with an empty prefix")
            }
        }
    }
}

impl std::error::Error for ConfigError {}
