//! Content-derived sameness, and a transfer that conserves what it moves.
//!
//! Two instances of one item at one revision are interchangeable, because nothing distinguishes
//! them: the same bytes, the same lineage, the same rules. A new revision is a different thing, and
//! two items never share an identity. Both facts are derived from a digest rather than declared by
//! a serial number, so two stores that never talk agree on which instance is which.
//!
//! A sealed draw is the same idea over three other inputs: the collection it was drawn from, the
//! hash of the seed it was drawn with, and the version of the algorithm that read the seed. The
//! same three inputs name the same draw.
//!
//! # The two keys
//!
//! | key | inputs | function |
//! |---|---|---|
//! | item revision | item id, revision | [`item_key`] |
//! | sealed draw | collection, seed hash, algorithm version | [`draw_key`] |
//!
//! [`interchangeable`] is the question the item key exists to answer, and it answers it by
//! comparing keys rather than by comparing the pair field by field: if two keys are equal then no
//! instance can tell the two apart, and that is the definition this crate ships.
//!
//! Both keys are 64 lowercase hex characters: the SHA-256 of the reference's domain-tagged
//! encoding, rendered lowercase. The encoding is reproduced byte for byte, because the tag sits
//! inside the bytes it labels and a single character of it would move every key ever issued. The
//! tags are therefore opaque here: they are the reference's domain tags, kept for compatibility
//! and presented as nothing else. `tests/vectors/keys.json` holds keys computed by the reference
//! itself; if a digest here disagrees with one of them, this crate is wrong.
//!
//! # The transfer
//!
//! [`transfer`] moves a positive quantity of one key from one holder to another and answers the
//! holdings that result. It is a pure function: the ledger it is given comes back unchanged, and
//! the caller stores what it returns.
//!
//! The reference implementation debited the sender and stopped there, leaving the credit to a
//! database trigger that ran in the same statement. A pure port of that function destroys
//! quantity: the sender is short and nobody is up. So this crate performs both sides in one call
//! and returns both, and [`Applied`] always satisfies
//!
//! ```text
//! sender.before() - sender.after() == quantity == receiver.after() - receiver.before()
//! ```
//!
//! When both sides are rows of one ledger, which is how [`Holdings`] models them, the stronger
//! statement holds as well: the total across every row is the same before and after.
//!
//! # Where this port differs from the reference
//!
//! Each difference answers a gotcha from the story, carries a stable [`Error::code`], and has a
//! test.
//!
//! 1. **The transfer credits the receiver.** As above. There is no one-sided shape here, not even
//!    as a compatibility helper, because the one-sided shape is the defect: a caller that wanted
//!    the old behaviour would be asking for a function that loses quantity. A transfer whose two
//!    sides are the same holder is refused ([`Error::SameHolder`]) rather than moving nothing and
//!    reporting success.
//! 2. **A delimiter in a draw's collection or seed hash is refused**
//!    ([`Error::CollectionDelimiter`], [`Error::SeedHashDelimiter`]). The reference joined the
//!    three inputs with `:`, so a collection `a:b` with seed hash `c` and a collection `a` with
//!    seed hash `b:c` hashed the same text and shared one identity. The encoding is kept for
//!    inputs that cannot contain the delimiter, because those are the inputs the pinned vectors
//!    cover; a field that can contain it is refused rather than re-encoded, because a
//!    length-prefixed or escaped encoding would move every key, including the pinned ones.
//! 3. **A negative stored quantity is refused** ([`Error::NegativeHolding`]). A row of `-5` passed
//!    the reference's `held < quantity` test and moved on. The database twin refuses that row with
//!    `quantity >= 0`, and so does this crate: every row is checked before any is written.
//! 4. **The domain tags are the reference's bytes, not product vocabulary.** See above.
//! 5. **Errors are typed.** The reference raised an untyped `ValueError` with the code embedded in
//!    a message string. Every refusal here is an [`Error`] variant with a stable
//!    [`code`](Error::code) a caller can branch on.
//! 6. **Quantities are checked.** A credit that would leave the signed range is refused
//!    ([`Error::QuantityOverflow`]) instead of wrapping, and every debit, credit and total uses
//!    checked arithmetic. The ledger is signed because a stored row must be able to carry the
//!    corrupt negative value that gotcha 3 is about; a requested quantity is refused unless it is
//!    positive.
//!
//! # Determinism
//!
//! Rows are ordered by holder, then by key, and never by a digest or a rendered string. No hash map
//! is iterated. Two ledgers assembled from the same rows in different orders iterate and total
//! identically, and a ledger that fails several checks answers the same refusal however it was
//! assembled.
//!
//! # No ambient authority
//!
//! No clock, no randomness, no environment, no socket, no file. Holdings arrive as an argument and
//! the result is a value.
//!
//! # Example
//!
//! ```
//! use revision_identity::{Holdings, draw_key, interchangeable, item_key, transfer};
//!
//! fn main() -> Result<(), revision_identity::Error> {
//!     // Equal keys, and only equal keys, mean two instances are interchangeable.
//!     assert!(interchangeable((7, 3), (7, 3)));
//!     assert!(!interchangeable((7, 3), (7, 4)));
//!
//!     let key = item_key(7, 3);
//!     assert_eq!(key.len(), 64);
//!     assert_eq!(key, item_key(7, 3));
//!
//!     // A draw is named by its collection, its seed hash and the algorithm version.
//!     let draw = draw_key("deck-a", "9f86d081884c7d65", 1)?;
//!     assert_eq!(draw.len(), 64);
//!     // A collection slug carrying the join delimiter has no key at all.
//!     let refused = draw_key("deck:a", "9f86d081884c7d65", 1).expect_err("a delimited slug");
//!     assert_eq!(refused.code(), "collection_delimiter");
//!
//!     // A transfer debits one side and credits the other in the same call.
//!     let ledger = Holdings::new().with("alice", &key, 10);
//!     let applied = transfer(&ledger, "alice", "bob", &key, 4)?;
//!     assert_eq!(applied.sender().after(), 6);
//!     assert_eq!(applied.receiver().after(), 4);
//!     assert_eq!(applied.quantity(), 4);
//!
//!     // Nothing is created or destroyed: the total across the ledger is unchanged.
//!     assert_eq!(applied.holdings().total()?, ledger.total()?);
//!     assert_eq!(ledger.held("alice", &key), 10, "the input was not touched");
//!     Ok(())
//! }
//! ```

mod error;
mod key;
mod ledger;

pub use error::Error;
pub use key::{draw_key, interchangeable, item_key};
pub use ledger::{Applied, Balance, Holdings, transfer};
