//! `seeded-draw` -- a reproducible seeded selection: a draw is a pure function of (collection, seed,
//! algorithm version).
//!
//! The crate answers one question: given a declared slot list, a pool of items and a seed, which
//! items were picked? Every input that decides the answer is a parameter, there is no clock, no
//! environment, no socket and no random source, and a draw is reproducible by anyone holding the
//! same inputs.
//!
//! ```text
//! let odds = Odds::new(Some(2), vec![Slot::new("common", 1), Slot::new("rare", 1)]);
//! let pool = vec![Item::new(1, "common", 1), Item::new(2, "rare", 1)];
//! let drawer = Drawer::new(TierSet::default_tiers());
//! let draw = drawer.generate("films-2026-11", &odds, &pool, "deadbeef")?;
//! assert!(drawer.verify(&draw, &odds, &pool));
//! assert_eq!(draw.picks().len(), 2);
//! ```
//!
//! # The seed is the only entropy
//!
//! A draw without a seed is refused with `no-seed` and never falls back to ambient randomness. That
//! refusal is the point of the crate: a draw that could be reproduced only by chance would be a draw
//! nobody can check. The seed is also never published. A [`Draw`] carries it so it can re-derive
//! itself, and its rendering exposes `seed_hash = hex(SHA-256(seed))` instead, so a published draw
//! commits to its seed without revealing it.
//!
//! # Order is part of the algorithm
//!
//! The pool is sorted by item id before anything is picked, and the candidate list a pick indexes
//! into is in ascending item-id order. A pool handed over in another order - a different row order,
//! a reversed vector, a rewritten table - draws exactly the same picks. That property is what makes
//! a draw a function of the *set* of items rather than of the order a store happened to return them
//! in, and it is why this crate states order as part of the algorithm rather than as an
//! implementation detail.
//!
//! # The draw
//!
//! For slot number `n`, counting from 0 **across the whole draw** and not from 0 within a slot:
//!
//! ```text
//! value = first 8 bytes of SHA-256(seed + "|" + collection + "|" + str(n)), big-endian, as u64
//! pick  = candidates[value % candidates.len()]
//! ```
//!
//! `candidates` is the slot tier's items in ascending item-id order, minus the items the draw has
//! already used unless the slot declares `allow_duplicates`. The used set spans the whole draw: a
//! pick in one slot is unavailable to every later slot that does not allow duplicates, including a
//! later slot of the same tier. Every pick joins the used set, whether or not its slot allowed
//! duplicates.
//!
//! Each [`Pick`] records its slot number, the item id, the item's revision at generation time, and
//! its tier. A draw therefore records what it drew and what the pool said about it at that moment.
//!
//! # What is refused
//!
//! | code | when |
//! |---|---|
//! | `no-seed` | the seed is absent or empty |
//! | `stream-ambiguous` | the seed or the collection contains `\|` |
//! | `odds-invalid` | no slots, a negative count, a negative declared size, a declared size that disagrees with the slot total, a total of zero, or arithmetic that overflows |
//! | `draw-too-large` | the declared total is above the drawer's bound |
//! | `duplicate-item` | two pool entries carry the same item id |
//! | `unknown-tier` | a pool item or a slot names a tier the vocabulary does not declare |
//! | `pool-empty` | a declared tier has no items left to pick |
//! | `tier-invalid` | the tier vocabulary is empty, has an empty name, or names a tier twice |
//!
//! # Deliberate divergences from the reference
//!
//! Each of these is a decision, not an accident, and each has a test in `tests/gotchas.rs`:
//!
//! 1. **Counts are typed, not coerced.** The reference called `int()` on every count, so `"3"` and
//!    `3.9` were 3 and `true` was 1, while `None` raised an untyped error; a negative count was
//!    silently skipped while still counting toward the declared total, so a lone `-1` slot with no
//!    declared size returned an empty draw. Here a count is an `i64` in the type, so nothing can be
//!    coerced into one, and a negative count, a negative declared size, a total of zero and a
//!    declared size of zero are all `odds-invalid`.
//! 2. **The declared total is bounded.** The reference bounded nothing: a slot count of a million
//!    with duplicates allowed produced a million picks. [`Drawer`] holds the total to
//!    [`DEFAULT_MAX_DRAW_SIZE`] (30, which is the source schema's cap) or to whatever the caller sets
//!    with [`Drawer::with_max_draw_size`], checked with checked addition before any pick is
//!    allocated.
//! 3. **The stream preimage delimiter is not ambiguous.** `seed|collection|slot` lets `("a|b", "c")`
//!    and `("a", "b|c")` share a stream. Version 1 must stay byte-compatible with the reference, so
//!    rather than changing the preimage under the same version this crate refuses a seed or
//!    collection containing `|` with `stream-ambiguous`. A length-prefixed encoding, if it is ever
//!    needed, is a later algorithm version.
//! 4. **Modulo bias is kept and documented.** `value % len` favours the first `2^64 % len`
//!    candidates by one value out of 2^64 when `len` does not divide 2^64. Changing it would change
//!    every draw ever taken, so it is part of algorithm version 1 rather than a defect to fix.
//! 5. **A duplicate item id is refused.** The reference kept both entries, so with duplicates
//!    disallowed the second became unreachable once the first was used and the draw silently
//!    depended on which entry had been indexed. A pool that cannot say which entry is meant is
//!    refused with `duplicate-item`.
//! 6. **An undeclared slot tier is `unknown-tier`.** The reference reported it as `pool-empty`, which
//!    is a different fault from a declared tier that happens to hold no items; both codes exist
//!    here and each names its own case.
//! 7. **Verification compares fields, not renderings.** The reference compared two sorted JSON
//!    renderings; a rendering can make two different draws look equal, so
//!    [`Drawer::verify`] compares the collection, the seed hash, the algorithm version and every
//!    pick by value. A stored algorithm version this crate does not implement is invalid.
//! 8. **The tier vocabulary is caller data.** [`TierSet`] is declared by the caller, with the order
//!    it declares, and defaults to the four generic names for callers who want them.
//!
//! # What is not here
//!
//! No I/O, no clock, no environment, no socket, no shell, no randomness, and no dependency beyond a
//! SHA-256 implementation. The seed is the caller's, and so is everything a draw is made of.
//!
//! # Example
//!
//! ```
//! use seeded_draw::{hash_seed, Drawer, Item, Odds, Refusal, Slot, TierSet};
//!
//! fn main() -> Result<(), Refusal> {
//!     let drawer = Drawer::new(TierSet::new(&["common", "rare"])?);
//!     let odds = Odds::new(None, vec![Slot::new("common", 2), Slot::new("rare", 1)]);
//!     let pool = vec![
//!         Item::new(3, "rare", 4),
//!         Item::new(1, "common", 1),
//!         Item::new(2, "common", 1),
//!     ];
//!
//!     let draw = drawer.generate("films-2026-11", &odds, &pool, "deadbeef")?;
//!     assert_eq!(draw.picks().len(), 3);
//!     assert_eq!(draw.seed_hash(), hash_seed("deadbeef"));
//!     assert!(drawer.verify(&draw, &odds, &pool));
//!
//!     // A draw without a seed is refused rather than taken from ambient randomness.
//!     assert_eq!(
//!         drawer
//!             .generate("films-2026-11", &odds, &pool, "")
//!             .unwrap_err()
//!             .code(),
//!         "no-seed"
//!     );
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

mod draw;
mod drawer;
mod item;
mod odds;
mod refusal;
mod tier;

pub use draw::{Draw, Pick};
pub use drawer::{ALGORITHM_VERSION, DEFAULT_MAX_DRAW_SIZE, Drawer, hash_seed, stream_value};
pub use item::Item;
pub use odds::{Odds, Slot};
pub use refusal::Refusal;
pub use tier::{DEFAULT_TIERS, TierSet};
