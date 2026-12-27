//! The chain: entries in urn order, each hashed over the one before it.
//!
//! A manifest is a read-only projection of an entry set. Each entry is a urn and a body; the
//! entries are sorted by urn and sealed in that order, so the head depends on what the set
//! contains and not on the order a caller added it. Two projections of the same content have the
//! same head; two projections that differ anywhere have different heads (DESIGN R2).
//!
//! The link is the reference's rule, byte for byte:
//!
//! ```text
//! hash(row) = hex(sha256(prev_hash || canonical({"urn": urn, "body": body})))
//! ```
//!
//! `prev_hash` is the *text* of the previous row's hash, so the sixty-four ASCII characters are
//! hashed, not the thirty-two bytes they denote. The first row's previous hash is [`GENESIS`].
//!
//! A urn sorts by code point, which for UTF-8 is byte order: `ledger:item/z` comes before
//! `ledger:item/<U+00E9>`, because `z` is U+007A and the accented urn is U+00E9. A [`BTreeMap`]
//! gives that order for free, which is why the bodies are kept in one.
//!
//! # What the head does not commit to
//!
//! `domain`, `source` and the schema identifier are written into the document and are *not* in
//! the chain: changing any of them leaves the head unchanged (measured against the reference).
//! The head is a commitment to the entry set alone, so a verifier that needs the metadata to be
//! covered has to cover it itself - for example by hashing the document bytes rather than
//! comparing heads.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use sha2::{Digest, Sha256};

use crate::document::{entries, field};
use crate::error::Error;
use crate::value::{Integer, Value, canonical_bytes};

/// The hash a chain starts from: sixty-four zeros.
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// The schema identifier a document carries when the caller does not supply one.
///
/// The reference hardcoded its estate's name here, which is vocabulary a public crate must not
/// carry. The identifier is a parameter ([`Manifest::with_schema`]) with this generic default;
/// it is written into the document and is not part of the chain.
pub const DEFAULT_SCHEMA: &str = "diverge.manifest/v1";

/// One sealed row: a urn, its body, the link it was sealed against, and its hash.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// The urn the row is keyed by.
    pub urn: String,
    /// The body the row hashes.
    pub body: Value,
    /// The previous row's hash, or [`GENESIS`] for the first row.
    pub prev_hash: String,
    /// This row's hash.
    pub hash: String,
}

impl Row {
    /// The row as the document writes it: four fields, canonically ordered when written.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::object([
            ("urn", Value::text(self.urn.as_str())),
            ("body", self.body.clone()),
            ("prev_hash", Value::text(self.prev_hash.as_str())),
            ("hash", Value::text(self.hash.as_str())),
        ])
    }
}

/// `hex(sha256(prev_hash || canonical payload))`, rendered lowercase.
///
/// # Errors
/// [`Error::PrevHashNotHex`] when `prev_hash` is not sixty-four lowercase hex characters (the
/// reference checked the length only), and [`Error::FloatRefused`] or [`Error::TooDeep`] when the
/// payload cannot be canonicalised.
pub fn entry_hash(prev_hash: &str, payload: &Value) -> Result<String, Error> {
    if !is_lower_hex_64(prev_hash) {
        return Err(Error::PrevHashNotHex {
            prev_hash: prev_hash.to_owned(),
        });
    }
    let mut hasher = Sha256::new();
    hasher.update(prev_hash.as_bytes());
    hasher.update(canonical_bytes(payload)?);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    Ok(out)
}

/// Whether text is exactly sixty-four characters of `[0-9a-f]`.
fn is_lower_hex_64(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// A domain's entries, sealed into one chain in urn order.
///
/// The manifest is read-only at its origin and this type never writes back: it holds the entry
/// set it was given and answers rows, a head, a document and a diff from it.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    domain: String,
    source: String,
    schema: String,
    bodies: BTreeMap<String, Value>,
}

impl Manifest {
    /// An empty manifest that carries [`DEFAULT_SCHEMA`].
    #[must_use]
    pub fn new(domain: impl Into<String>, source: impl Into<String>) -> Self {
        Self {
            domain: domain.into(),
            source: source.into(),
            schema: String::from(DEFAULT_SCHEMA),
            bodies: BTreeMap::new(),
        }
    }

    /// An empty manifest that carries an identifier the caller supplies.
    ///
    /// The identifier is written into the document as `manifest` and is not part of the chain, so
    /// two manifests that differ only in it have the same head.
    #[must_use]
    pub fn with_schema(
        domain: impl Into<String>,
        source: impl Into<String>,
        schema: impl Into<String>,
    ) -> Self {
        Self {
            domain: domain.into(),
            source: source.into(),
            schema: schema.into(),
            bodies: BTreeMap::new(),
        }
    }

    /// Add one entry.
    ///
    /// # Errors
    /// [`Error::DuplicateUrn`] when the urn is already present: one urn holds one body, and a
    /// second body for it is a manifest with two answers to one name.
    pub fn add(&mut self, urn: impl Into<String>, body: Value) -> Result<(), Error> {
        let urn = urn.into();
        if self.bodies.contains_key(&urn) {
            return Err(Error::DuplicateUrn { urn });
        }
        self.bodies.insert(urn, body);
        Ok(())
    }

    /// The number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    /// Whether the manifest holds no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    /// The domain this projection is of.
    #[must_use]
    pub fn domain(&self) -> &str {
        &self.domain
    }

    /// The origin this projection was read from.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The schema identifier the document carries.
    #[must_use]
    pub fn schema(&self) -> &str {
        &self.schema
    }

    /// The entries in urn order, each linked to the one before.
    ///
    /// # Errors
    /// [`Error::FloatRefused`] or [`Error::TooDeep`] when a body cannot be canonicalised: a chain
    /// over a value the canonical form refuses cannot be sealed, because the bytes it would be
    /// sealed over do not exist.
    pub fn rows(&self) -> Result<Vec<Row>, Error> {
        let mut out = Vec::with_capacity(self.bodies.len());
        let mut prev = String::from(GENESIS);
        for (urn, body) in &self.bodies {
            let hash = entry_hash(&prev, &payload(urn, body))?;
            out.push(Row {
                urn: urn.clone(),
                body: body.clone(),
                prev_hash: prev,
                hash: hash.clone(),
            });
            prev = hash;
        }
        Ok(out)
    }

    /// The last row's hash, or [`GENESIS`] when there are no rows.
    ///
    /// # Errors
    /// As [`Manifest::rows`].
    pub fn head(&self) -> Result<String, Error> {
        Ok(self
            .rows()?
            .last()
            .map_or_else(|| String::from(GENESIS), |row| row.hash.clone()))
    }

    /// The document: the rows, the count, the head and the metadata around them.
    ///
    /// # Errors
    /// As [`Manifest::rows`].
    pub fn document(&self) -> Result<Value, Error> {
        let rows = self.rows()?;
        let head = rows
            .last()
            .map_or_else(|| String::from(GENESIS), |row| row.hash.clone());
        let count = rows.len();
        Ok(Value::object([
            ("manifest", Value::text(self.schema.as_str())),
            ("domain", Value::text(self.domain.as_str())),
            ("source", Value::text(self.source.as_str())),
            (
                "entries",
                Value::Array(rows.iter().map(Row::to_value).collect()),
            ),
            ("count", Value::Integer(Integer::from_usize(count))),
            ("head", Value::text(head)),
        ]))
    }

    /// The document's canonical bytes: what a signature would cover.
    ///
    /// # Errors
    /// As [`Manifest::rows`].
    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        canonical_bytes(&self.document()?)
    }

    /// The urns whose entry hash differs from a previously seen document's, including urns the
    /// previous document held and this one does not (withdrawn).
    ///
    /// This is the reference's diff, kept as it was: an entry's hash covers every entry before
    /// it, so changing an early body moves every later hash and every later urn is reported. The
    /// list is therefore "what a head comparison cannot tell you", not "which bodies changed".
    /// A body-level diff would need the previous bodies as well as their hashes and is not
    /// offered here; a caller that wants one compares bodies itself, and the urns it must look at
    /// are exactly these.
    ///
    /// # Errors
    /// [`Error::DocumentNotAnObject`], [`Error::EntriesMissing`], [`Error::EntriesNotAnArray`],
    /// [`Error::EntryNotAnObject`], [`Error::UrnNotAString`], and [`Error::UrnMissing`] when a
    /// previous row has no urn to be named by.
    pub fn differs_from(&self, previous: &Value) -> Result<Vec<String>, Error> {
        let rows = self.rows()?;
        let mut mine: BTreeMap<&str, &str> = BTreeMap::new();
        for row in &rows {
            mine.insert(row.urn.as_str(), row.hash.as_str());
        }
        let mut theirs: BTreeMap<&str, Option<&str>> = BTreeMap::new();
        for entry in entries(previous)? {
            let urn = match entry.urn {
                Some(urn) => urn,
                None => return Err(Error::UrnMissing { index: entry.index }),
            };
            theirs.insert(urn, entry.hash.and_then(Value::as_text));
        }
        let mut out: Vec<String> = Vec::new();
        for (urn, hash) in &mine {
            if theirs.get(urn).copied().flatten() != Some(*hash) {
                out.push((*urn).to_owned());
            }
        }
        for urn in theirs.keys() {
            if !mine.contains_key(urn) {
                out.push((*urn).to_owned());
            }
        }
        out.sort_unstable();
        Ok(out)
    }
}

/// The payload a row's hash is taken over: the urn and the body, nothing else.
fn payload(urn: &str, body: &Value) -> Value {
    Value::object([("urn", Value::text(urn)), ("body", body.clone())])
}

/// A document's head, read as text when it is a string.
///
/// Used by callers that compare two projections by head; not used by [`crate::verify`], which
/// reports a head it cannot read rather than returning it.
#[must_use]
pub fn head_of(document: &Value) -> Option<&str> {
    field(document, "head").and_then(Value::as_text)
}
