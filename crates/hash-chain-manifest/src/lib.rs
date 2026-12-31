//! A read-only entry set sealed into one chain, so two projections compare by head.
//!
//! A manifest is a projection of a book of what exists: an entry is a urn and a body, and a
//! manifest is its entries in **urn order**, each sealed over the one before it. Nothing here
//! writes anywhere. A projection copies outward; re-projecting an unchanged set answers
//! "unchanged" by comparing one hash rather than by re-reading everything (DESIGN R2).
//!
//! ```text
//! entries: {urn -> body}  --sort by urn-->  rows  --link-->  head
//! ```
//!
//! # The document
//!
//! [`Manifest::document`] is a [`Value`]: an object with `manifest` (the schema identifier),
//! `domain`, `source`, `entries`, `count` and `head`. Each row is `urn`, `body`, `prev_hash` and
//! `hash`. [`Manifest::to_bytes`] is that document in canonical form - the bytes a signature
//! would cover - and `tests/vectors/chain.json` holds the reference's own bytes for the pinned
//! fixture, so a disagreement is this crate's fault.
//!
//! The schema identifier is the caller's ([`Manifest::with_schema`]) and defaults to
//! [`DEFAULT_SCHEMA`]. The reference hardcoded its estate's name there; a public crate carries
//! vocabulary only as data, and the fixtures use neutral urns such as `ledger:item/a`.
//!
//! # The chain
//!
//! ```text
//! hash(row) = hex(sha256(prev_hash || canonical({"urn": urn, "body": body})))
//! ```
//!
//! `prev_hash` is the previous row's hash as *text* - the sixty-four ASCII characters, not the
//! thirty-two bytes they denote - and the first row's is [`GENESIS`], sixty-four zeros. A urn
//! sorts by code point, which for UTF-8 is byte order: `ledger:item/z` comes before
//! `ledger:item/<U+00E9>` (U+007A before U+00E9). So the head is a function of the entry set
//! alone: two manifests that added the same entries in different orders have the same rows, the
//! same bytes and the same head, and one changed body moves every hash from there to the head.
//!
//! # Canonical form
//!
//! [`CANONICAL_FORM`], reproduced byte for byte from the reference: sorted keys at every level,
//! `,` and `:` with no spaces, UTF-8 with non-ASCII written rather than escaped, the five short
//! control escapes plus `\u00xx` for the rest of C0, integers in decimal, and floats refused.
//!
//! `canonical-json` is not used, though it is allowed: it refuses non-ASCII object keys (the
//! reference sorts them by code point and writes them) and it strips `storage.signed_manifest`
//! from any document before writing (a body could contain that shape). Either difference would
//! be a byte disagreement, and a byte disagreement is a broken vector. This crate therefore
//! implements the form itself and pins it in `tests/canonical.rs`.
//!
//! # Verification
//!
//! [`verify`] walks a document from genesis and returns every [`Break`], with the reference's
//! literals: `<head>` for the head comparison and `<unnamed>` for a row with no urn. Read
//! [`verify`]'s documentation for the order the checks run in and for what this walk still
//! cannot detect - a chain commits to its last hash, and a caller that knows the expected head
//! must compare it.
//!
//! # The diff
//!
//! [`Manifest::differs_from`] names the urns whose entry hash differs from a previously seen
//! document's, plus the urns that document held and this one does not (withdrawn). Because a
//! row's hash covers the row before it, a changed early body makes every later urn differ too:
//! the answer is "everything a head comparison would have hidden", which is what the reference
//! answered and what a caller re-reading those urns needs.
//!
//! # Where this port differs from the reference
//!
//! Each difference answers a gotcha from the story, carries a stable code, and has a test.
//!
//! 1. **Floats are refused** ([`Error::FloatRefused`]). The reference's docstring said no floats
//!    and its serialiser wrote `1.5`, `1e+300` and `1e-07` in Python's `repr` form; only NaN and
//!    the infinities were refused. A hash over a float is a hash over one language's formatting
//!    of a number, so the type is refused here, as `canonical-json` refuses it, and money stays an
//!    integer in its minor unit (DESIGN R5).
//! 2. **A previous hash must be sixty-four lowercase hex characters**
//!    ([`Error::PrevHashNotHex`]). The reference checked the length only, so `z` repeated
//!    sixty-four times could be hashed into a chain as a link.
//! 3. **A missing link, a missing head and a wrong count are breaks**. The reference skipped the
//!    link check when `prev_hash` was absent or null, skipped the head check when `head` was
//!    absent, null or empty, and never compared `count` with the entries
//!    ([`BreakKind::MissingLink`], [`BreakKind::MissingHead`], [`BreakKind::Count`]). What is
//!    still not detectable - a tail dropped with `head` and `count` rewritten to agree - is
//!    documented where a caller will read it, on [`verify`].
//! 4. **Order and duplicates are named** ([`BreakKind::Order`], [`BreakKind::Duplicate`]).
//!    Verification sorted the entries, so a document out of urn order verified clean, and a
//!    duplicate urn was caught only through the hash of the row after it.
//! 5. **Every malformed document is a typed refusal, never a panic and never sound.** The
//!    reference raised `TypeError` for `entries: null` and for a null urn, raised `AttributeError`
//!    for a non-object entry or a non-object document, and read `entries` as an object as an
//!    empty chain; a missing `entries` field was read as an empty list. All of them are [`Error`]
//!    variants here, and nothing in this crate indexes, slices or unwraps.
//! 6. **A JSON object key is text.** The reference turned `true` into `"true"` and raised on
//!    `true` next to `"a"`. Objects here are `BTreeMap<String, Value>`, so the shape cannot be
//!    built.
//! 7. **A lone surrogate cannot exist.** A Python string could hold one and then failed to
//!    encode to UTF-8; a Rust string cannot hold one, so hashing always has bytes.
//! 8. **No estate vocabulary.** The schema identifier is a parameter with a generic default, the
//!    fixtures use neutral urns, and no domain, source or product name is compiled in.
//! 9. **`domain`, `source` and `manifest` are not in the chain**, and changing any of them leaves
//!    the head unchanged (measured against the reference). The head is a commitment to the entry
//!    set; a caller that needs the metadata covered hashes the document bytes instead.
//! 10. **The diff reports chain propagation**, as the reference did: a changed early entry makes
//!     every later hash differ, so unchanged later urns are listed too. Kept and documented
//!     rather than changed, because the list is what a caller must re-read; see
//!     [`Manifest::differs_from`].
//!
//! # Determinism
//!
//! Everything is ordered by field: entries by urn (code point), breaks by the order the checks
//! run, a diff by urn. No hash map is ever iterated, no rendered digest is used as a tie-break,
//! and no identity is derived from a rendered string.
//!
//! # No ambient authority
//!
//! No clock, no randomness, no environment, no socket, no file. Entries arrive as arguments and a
//! document arrives as a value.
//!
//! # Example
//!
//! ```
//! use hash_chain_manifest::{Manifest, Value, verify};
//!
//! let mut manifest = Manifest::new("ledger", "book");
//! manifest
//!     .add("ledger:item/b", Value::text("second"))
//!     .expect("a urn no entry holds yet");
//! manifest
//!     .add("ledger:item/a", Value::text("first"))
//!     .expect("a urn no entry holds yet");
//! let head = manifest.head().expect("a head");
//!
//! // The same entries added in another order are the same projection.
//! let mut reordered = Manifest::new("ledger", "book");
//! reordered
//!     .add("ledger:item/a", Value::text("first"))
//!     .expect("a urn no entry holds yet");
//! reordered
//!     .add("ledger:item/b", Value::text("second"))
//!     .expect("a urn no entry holds yet");
//! assert_eq!(reordered.head().expect("a head"), head);
//!
//! // Verification walks from genesis and names every break it finds.
//! let document = manifest.document().expect("a document");
//! assert!(verify(&document).expect("a walk over a document").is_empty());
//!
//! // One changed body moves the head, so two projections compare by one hash.
//! let mut changed = Manifest::new("ledger", "book");
//! changed
//!     .add("ledger:item/a", Value::text("first"))
//!     .expect("a urn no entry holds yet");
//! changed
//!     .add("ledger:item/b", Value::text("changed"))
//!     .expect("a urn no entry holds yet");
//! assert_ne!(changed.head().expect("a head"), head);
//! ```

mod chain;
mod document;
mod error;
mod value;
mod verify;

pub use chain::{DEFAULT_SCHEMA, GENESIS, Manifest, Row, entry_hash, head_of};
pub use error::Error;
pub use value::{CANONICAL_FORM, Integer, MAX_DEPTH, Value, canonical_bytes, canonical_string};
pub use verify::{Break, BreakKind, verify};
