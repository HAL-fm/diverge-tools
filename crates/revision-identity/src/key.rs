//! The two content-derived keys.

use std::fmt::Write as _;

use sha2::{Digest, Sha256};

use crate::Error;

/// The reference's domain tag for an item-revision key.
///
/// A domain tag is inside the bytes it labels, so this text is part of every item key this
/// ordering can produce. It is reproduced byte for byte from the reference and it is not a name:
/// it is the opaque leading text of that encoding, kept so this crate and the reference answer the
/// same digest for the same input. Editing it moves every key, including the pinned vectors in
/// `tests/vectors/keys.json`.
const ITEM_DOMAIN: &str = "card:";

/// The reference's domain tag for a draw key. Same rule as [`ITEM_DOMAIN`].
const DRAW_DOMAIN: &str = "pack:";

/// `hex(sha256(bytes))`, lowercase, 64 characters.
fn hex_digest(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        // Writing into a `String` cannot fail, and a 32-byte digest is exactly 64 characters.
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The key of one item at one revision.
///
/// Equal keys mean interchangeable instances; different keys mean different things. Both fields
/// are integers, so the encoding's `:` separator is unambiguous here by construction: an integer
/// has no room to carry a delimiter.
#[must_use]
pub fn item_key(item: i64, revision: i64) -> String {
    hex_digest(format!("{ITEM_DOMAIN}{item}:rev:{revision}").as_bytes())
}

/// The key of a sealed draw: its collection, its seed hash, and the algorithm version.
///
/// The reference joined the three fields with `:`, which is only unambiguous while neither text
/// field can contain one. A seed hash is a hex digest and cannot, but a collection slug can, so a
/// slug containing `:` is refused rather than joined: the alternative encoding would move every
/// key, including the reference's, and the vectors pin the reference's.
///
/// # Errors
///
/// [`Error::CollectionDelimiter`] when the collection slug contains `:`, and
/// [`Error::SeedHashDelimiter`] when the seed hash does.
pub fn draw_key(collection: &str, seed_hash: &str, version: i64) -> Result<String, Error> {
    if collection.contains(':') {
        return Err(Error::CollectionDelimiter {
            collection: collection.to_owned(),
        });
    }
    if seed_hash.contains(':') {
        return Err(Error::SeedHashDelimiter {
            seed_hash: seed_hash.to_owned(),
        });
    }
    Ok(hex_digest(
        format!("{DRAW_DOMAIN}{collection}:{seed_hash}:v{version}").as_bytes(),
    ))
}

/// Whether two (item, revision) pairs are interchangeable.
///
/// They are exactly when their keys are equal, which is the same as saying the revision gives no
/// instance anything to tell the two apart. Equal item and revision, yes; a new revision, no; a
/// different item, no.
#[must_use]
pub fn interchangeable(a: (i64, i64), b: (i64, i64)) -> bool {
    let (a_item, a_revision) = a;
    let (b_item, b_revision) = b;
    item_key(a_item, a_revision) == item_key(b_item, b_revision)
}
