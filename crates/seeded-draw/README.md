# seeded-draw

A reproducible seeded selection: a draw is a pure function of the collection, the seed and the
algorithm version. Given a declared slot list, a pool of items and a seed, `generate` says which
items were picked; `verify` re-derives the draw from the same inputs and says whether a stored draw
holds. There is no clock, no environment, no socket and no random source.

## Inputs and outputs

`TierSet::new(&[&str])` declares the tier vocabulary, and `Drawer::new(tiers)` takes it, with
`with_max_draw_size` narrowing the total. `Odds::new(Option<i64>, Vec<Slot>)` declares the slots -
`Slot::new(tier, count)` or `Slot::allowing_duplicates` - and `Item::new(id, tier, revision)` is one
pool entry. `Drawer::generate(collection, &Odds, &[Item], seed)` returns a `Draw`; `picks()` gives
`Pick` values carrying the slot number, item id, revision and tier, `seed_hash()` gives
`hex(SHA-256(seed))` so a published draw commits to its seed without revealing it, and
`collection()`, `algorithm_version()` and `seed_hash()` are what `verify` compares by value.

## Refusal codes

Every refusal is `Refusal` with a stable `code`:

| code | meaning |
|---|---|
| `no-seed` | the seed is absent or empty; a draw is never taken from ambient randomness |
| `stream-ambiguous` | the seed or the collection contains `\|`, so the stream preimage would be ambiguous |
| `odds-invalid` | no slots, a negative count or declared size, a declared size that disagrees with the slot total, a total of zero, or overflow |
| `draw-too-large` | the declared total is above the drawer's bound, checked before anything is allocated |
| `duplicate-item` | two pool entries carry the same item id |
| `unknown-tier` | a pool item or a slot names a tier the vocabulary does not declare |
| `pool-empty` | a declared tier has no items left to pick |
| `tier-invalid` | the tier vocabulary is empty, has an empty name, or names a tier twice |

## Seams the caller supplies

The tier vocabulary is caller data, with the order the caller declares it in. The seed is the
caller's, the pool is the caller's, and the collection name is an argument. The pool is sorted by
item id before anything is picked, so a pool handed over in another order draws exactly the same
picks - the draw is a function of the set of items, not of the order a store returned them in.

## Example

```rust
use seeded_draw::{hash_seed, Drawer, Item, Odds, Refusal, Slot, TierSet};

fn main() -> Result<(), Refusal> {
    let drawer = Drawer::new(TierSet::new(&["common", "rare"])?);
    let odds = Odds::new(None, vec![Slot::new("common", 2), Slot::new("rare", 1)]);
    let pool = vec![
        Item::new(3, "rare", 4),
        Item::new(1, "common", 1),
        Item::new(2, "common", 1),
    ];

    let draw = drawer.generate("films-2026-11", &odds, &pool, "deadbeef")?;
    assert_eq!(draw.picks().len(), 3);
    assert_eq!(draw.seed_hash(), hash_seed("deadbeef"));
    assert!(drawer.verify(&draw, &odds, &pool));

    // A draw without a seed is refused rather than taken from ambient randomness.
    assert_eq!(
        drawer
            .generate("films-2026-11", &odds, &pool, "")
            .unwrap_err()
            .code(),
        "no-seed"
    );
    Ok(())
}
```
