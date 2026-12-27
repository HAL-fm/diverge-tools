//! The eight divergences from the reference, one test each, plus the determinism properties the
//! crate claims and the renderings it must never produce.

use seeded_draw::{
    DEFAULT_MAX_DRAW_SIZE, DEFAULT_TIERS, Draw, Drawer, Item, Odds, Refusal, Slot, TierSet,
};

const COLLECTION: &str = "films-2026-11";

fn drawer() -> Drawer {
    Drawer::new(TierSet::default_tiers())
}

fn pool() -> Vec<Item> {
    let mut items = Vec::new();
    let mut id = 1;
    for (tier, count) in [("common", 9), ("uncommon", 5), ("rare", 2), ("mythic", 1)] {
        for _ in 0..count {
            items.push(Item::new(id, tier, 1));
            id += 1;
        }
    }
    items
}

fn odds() -> Odds {
    Odds::new(
        Some(5),
        vec![
            Slot::new("common", 3),
            Slot::new("uncommon", 1),
            Slot::new("rare", 1),
        ],
    )
}

fn code(result: Result<Draw, Refusal>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(refusal) => refusal.code(),
    }
}

fn ids(draw: &Draw) -> Vec<u64> {
    draw.picks().iter().map(|p| p.item_id).collect()
}

/// Divergence 1: a count is an integer by type, and a negative one is refused.
///
/// The reference ran `int()` on every count, so `"3"`, `3.9` and `true` all became counts and a
/// `-1` slot was skipped while still counting toward the declared total: one `-1` slot with no
/// declared size returned an empty draw. Here a count cannot be coerced, and a negative one is
/// `odds-invalid` rather than silently skipped.
#[test]
fn negative_count_is_refused() {
    let odds = Odds::new(None, vec![Slot::new("rare", -1)]);
    let refusal = drawer()
        .generate(COLLECTION, &odds, &pool(), "s")
        .expect_err("a negative count is not a draw");
    assert_eq!(refusal.code(), "odds-invalid");

    // The control: the same slot at a count of one draws, so the refusal is about the sign.
    let ok = Odds::new(None, vec![Slot::new("rare", 1)]);
    assert!(drawer().generate(COLLECTION, &ok, &pool(), "s").is_ok());
}

/// Divergence 1, second half: a negative declared size, and a declared total of zero.
#[test]
fn negative_or_zero_size_is_refused() {
    let negative = Odds::new(Some(-5), vec![Slot::new("common", 3)]);
    assert_eq!(
        code(drawer().generate(COLLECTION, &negative, &pool(), "s")),
        "odds-invalid"
    );

    let zero_total = Odds::new(Some(0), vec![Slot::new("common", 0)]);
    assert_eq!(
        code(drawer().generate(COLLECTION, &zero_total, &pool(), "s")),
        "odds-invalid"
    );

    let no_slots = Odds::new(None, Vec::new());
    assert_eq!(
        code(drawer().generate(COLLECTION, &no_slots, &pool(), "s")),
        "odds-invalid"
    );
}

/// Divergence 2: the declared total is bounded, and the bound is checked before allocation.
///
/// The reference bounded nothing: a slot count of a million with duplicates allowed produced a
/// million picks. The refusal here is reached by comparing the summed total against the bound, so no
/// pick buffer is sized from a caller's number before that comparison.
#[test]
fn oversized_total_is_refused_before_allocation() {
    let million = Odds::new(
        Some(1_000_000),
        vec![Slot::allowing_duplicates("rare", 1_000_000)],
    );
    let refusal = drawer()
        .generate(COLLECTION, &million, &pool(), "s")
        .expect_err("a million picks is above the bound");
    assert_eq!(refusal.code(), "draw-too-large");
    let detail = refusal.detail();
    assert!(
        detail.contains("1000000"),
        "detail names the total: {detail}"
    );
    assert!(detail.contains("30"), "detail names the bound: {detail}");

    // At the bound the draw is taken: 30 picks from two rare items, all of them declared duplicates.
    let at_bound = Odds::new(
        Some(DEFAULT_MAX_DRAW_SIZE as i64),
        vec![Slot::allowing_duplicates(
            "rare",
            DEFAULT_MAX_DRAW_SIZE as i64,
        )],
    );
    let draw = drawer()
        .generate(COLLECTION, &at_bound, &pool(), "s")
        .expect("a draw exactly at the bound is taken");
    assert_eq!(draw.picks().len(), 30);
    assert!(draw.picks().iter().all(|p| p.tier == "rare"));

    // One above it is refused.
    let above = Odds::new(Some(31), vec![Slot::allowing_duplicates("rare", 31)]);
    assert_eq!(
        code(drawer().generate(COLLECTION, &above, &pool(), "s")),
        "draw-too-large"
    );

    // The bound is the caller's, not a constant of the algorithm.
    let raised = drawer().with_max_draw_size(31);
    assert_eq!(
        raised
            .generate(COLLECTION, &above, &pool(), "s")
            .expect("the raised bound admits 31")
            .picks()
            .len(),
        31
    );
}

/// Divergence 3: the delimiter-joined preimage is refused rather than left ambiguous.
///
/// Version 1's preimage is `seed|collection|slot`, so `("a|b", "c")` and `("a", "b|c")` would share
/// one stream. The crate refuses either input carrying the delimiter, which keeps version 1
/// byte-compatible with the reference for every input it accepts and puts the ambiguity out of
/// reach rather than documenting it as a hazard.
#[test]
fn a_delimiter_in_the_seed_or_collection_is_refused() {
    let split_seed = drawer()
        .generate(COLLECTION, &odds(), &pool(), "a|b")
        .expect_err("a delimiter in the seed is ambiguous");
    assert_eq!(split_seed.code(), "stream-ambiguous");
    assert!(split_seed.detail().contains("seed"));

    let split_collection = drawer()
        .generate("a|b", &odds(), &pool(), "s")
        .expect_err("a delimiter in the collection is ambiguous");
    assert_eq!(split_collection.code(), "stream-ambiguous");
    assert!(split_collection.detail().contains("collection"));

    // The two pairs the reference could not tell apart are both refused, at the stream itself.
    assert_eq!(
        seeded_draw::stream_value("a|b", "c", 0)
            .expect_err("refused")
            .code(),
        "stream-ambiguous"
    );
    assert_eq!(
        seeded_draw::stream_value("a", "b|c", 0)
            .expect_err("refused")
            .code(),
        "stream-ambiguous"
    );

    // The control: a seed and collection with no delimiter share neither stream.
    let left = seeded_draw::stream_value("ab", "c", 0).expect("accepted");
    let right = seeded_draw::stream_value("a", "bc", 0).expect("accepted");
    assert_ne!(left, right);
}

/// Divergence 4: `value % len` is kept, and the bias it carries is stated.
///
/// `2^64` is not a multiple of 3, so a 3-candidate tier has `2^64 % 3 == 1`: one candidate is
/// reachable by one more value out of 2^64 than the other two. Changing the rule would change every
/// draw ever taken, so the bias is part of algorithm version 1. The picks below are the reference's
/// own, and each is `candidates[value % 3]` in ascending id order.
#[test]
fn modulo_selection_is_pinned_including_its_bias() {
    let three = vec![
        Item::new(1, "common", 1),
        Item::new(2, "common", 1),
        Item::new(3, "common", 1),
    ];

    // Duplicates disallowed: the reference's own answer. The candidate list shrinks as items are
    // used, so slot 1 chooses between two candidates and slot 2 has no choice left.
    let distinct = Odds::new(Some(3), vec![Slot::new("common", 3)]);
    let draw = drawer()
        .generate(COLLECTION, &distinct, &three, "deadbeef")
        .expect("three distinct common items fill three slots");
    assert_eq!(ids(&draw), vec![2, 3, 1]);

    // Duplicates allowed: the candidate list stays the whole tier, so every pick is
    // `candidates[value % 3]` over the candidates in ascending id order.
    let repeating = Odds::new(Some(3), vec![Slot::allowing_duplicates("common", 3)]);
    let draw = drawer()
        .generate(COLLECTION, &repeating, &three, "deadbeef")
        .expect("three picks of a duplicated tier");
    assert_eq!(ids(&draw), vec![2, 1, 1]);

    // The bias, quantified: 2^64 mod 3 is 1, so the highest residue is one value short.
    let two_to_the_64: u128 = u128::from(u64::MAX) + 1;
    assert_eq!(two_to_the_64 % 3, 1);
    assert_eq!(two_to_the_64 % 2, 0);

    // And each pin is the modulo of the pinned stream value over the candidate order.
    let candidates = [1_u64, 2, 3];
    for pick in draw.picks() {
        let value = seeded_draw::stream_value("deadbeef", COLLECTION, pick.slot)
            .expect("the pinned inputs draw");
        let index = usize::try_from(value % 3).expect("a residue below three");
        assert_eq!(pick.item_id, candidates[index], "slot {}", pick.slot);
    }
}

/// Divergence 5: two pool entries with the same id are refused.
///
/// The reference kept both. With duplicates disallowed the second became unreachable the moment the
/// first was used, so the draw silently depended on which entry the index had kept, and the pool
/// could not say which one it meant.
#[test]
fn duplicate_pool_ids_are_refused() {
    let dup = vec![
        Item::new(5, "common", 1),
        Item::new(5, "common", 1),
        Item::new(6, "common", 1),
    ];
    let odds = Odds::new(Some(2), vec![Slot::new("common", 2)]);
    let refusal = drawer()
        .generate(COLLECTION, &odds, &dup, "s")
        .expect_err("an ambiguous pool is refused");
    assert_eq!(refusal.code(), "duplicate-item");
    assert!(refusal.detail().contains('5'));

    // The control: distinct ids draw.
    let distinct = vec![Item::new(5, "common", 1), Item::new(6, "common", 1)];
    assert!(drawer().generate(COLLECTION, &odds, &distinct, "s").is_ok());
}

/// Divergence 6: an undeclared slot tier is `unknown-tier`, not `pool-empty`.
///
/// The reference reported a slot naming a tier outside its vocabulary as an empty pool, which is a
/// different fault from a declared tier that happens to hold no items. Both codes exist here.
#[test]
fn an_undeclared_slot_tier_is_unknown_tier() {
    let odds = Odds::new(Some(1), vec![Slot::new("legendary", 1)]);
    let refusal = drawer()
        .generate(COLLECTION, &odds, &pool(), "s")
        .expect_err("legendary is not declared");
    assert_eq!(refusal.code(), "unknown-tier");

    // The contrasting case: a declared tier with no items is pool-empty.
    let empty = Vec::new();
    let declared = Odds::new(Some(1), vec![Slot::new("rare", 1)]);
    assert_eq!(
        code(drawer().generate(COLLECTION, &declared, &empty, "s")),
        "pool-empty"
    );

    // And an item whose tier the vocabulary does not know is unknown-tier too.
    let stray = vec![Item::new(1, "legendary", 1)];
    assert_eq!(
        code(drawer().generate(COLLECTION, &declared, &stray, "s")),
        "unknown-tier"
    );
}

/// Divergence 7: a stored algorithm version this crate does not implement is invalid.
///
/// The reference compared two sorted JSON renderings, which a rendering can make agree; this crate
/// compares fields, so a version, a seed hash or a pick that was changed cannot pass.
#[test]
fn a_changed_algorithm_version_fails_verification() {
    let draw = drawer()
        .generate(COLLECTION, &odds(), &pool(), "s")
        .expect("a draw");
    assert!(drawer().verify(&draw, &odds(), &pool()));

    let forged = Draw::from_parts(
        draw.collection(),
        "s",
        draw.seed_hash(),
        draw.algorithm_version() + 1,
        draw.picks().to_vec(),
    );
    assert!(
        !drawer().verify(&forged, &odds(), &pool()),
        "a version this crate does not implement verifies as false"
    );

    // A changed seed hash is the other field the reference's rendering compared; it fails here too.
    let rehashed = Draw::from_parts(
        draw.collection(),
        "s",
        "0000000000000000000000000000000000000000000000000000000000000000",
        draw.algorithm_version(),
        draw.picks().to_vec(),
    );
    assert!(!drawer().verify(&rehashed, &odds(), &pool()));

    // A changed tier on a pick is a change of value, not of rendering.
    let mut picks = draw.picks().to_vec();
    picks[0].tier = "mythic".to_owned();
    let retiered = Draw::from_parts(
        draw.collection(),
        "s",
        draw.seed_hash(),
        draw.algorithm_version(),
        picks,
    );
    assert!(!drawer().verify(&retiered, &odds(), &pool()));
}

/// The tier vocabulary is caller data: a caller's own names draw with the same rule.
#[test]
fn a_caller_declared_vocabulary_draws() {
    let tiers = TierSet::new(&["bronze", "silver", "gold"]).expect("three distinct names");
    let slide = Drawer::new(tiers);
    let items = vec![
        Item::new(1, "bronze", 1),
        Item::new(2, "bronze", 1),
        Item::new(3, "silver", 1),
        Item::new(4, "gold", 1),
    ];
    let odds = Odds::new(
        Some(3),
        vec![
            Slot::new("bronze", 1),
            Slot::new("silver", 1),
            Slot::new("gold", 1),
        ],
    );
    let draw = slide
        .generate("auction-7", &odds, &items, "deadbeef")
        .expect("a caller's vocabulary draws");
    assert_eq!(draw.picks().len(), 3);
    assert!(slide.verify(&draw, &odds, &items));
    assert_eq!(slide.tiers().names().len(), 3);
}

/// A vocabulary that cannot describe a draw is refused at construction.
#[test]
fn an_unusable_vocabulary_is_refused() {
    assert_eq!(TierSet::new(&[]).expect_err("empty").code(), "tier-invalid");
    assert_eq!(
        TierSet::new(&["rare", "rare"])
            .expect_err("a repeat")
            .code(),
        "tier-invalid"
    );
    assert_eq!(
        TierSet::new(&["rare", ""])
            .expect_err("an empty name")
            .code(),
        "tier-invalid"
    );
}

/// The default vocabulary is exactly the four generic names, and it passes its own validation.
///
/// `TierSet::default_tiers` skips validation because it ships its own literals; this is the test that
/// holds that decision honest.
#[test]
fn the_default_vocabulary_is_valid() {
    let default = TierSet::default_tiers();
    let validated =
        TierSet::new(DEFAULT_TIERS).expect("the default names are distinct and non-empty");
    assert_eq!(default, validated);
    assert_eq!(validated.names().len(), 4);
    assert!(!validated.is_empty());
    assert_eq!(TierSet::default(), validated);
}

// ported: selection tests::test_same_seed_same_pulls -- determinism over equal inputs
#[test]
fn the_same_inputs_give_equal_draws() {
    let a = drawer()
        .generate(COLLECTION, &odds(), &pool(), "deadbeef")
        .expect("a draw");
    let b = drawer()
        .generate(COLLECTION, &odds(), &pool(), "deadbeef")
        .expect("a draw");
    assert_eq!(a, b);
}

/// A shuffled pool draws identical picks: order is part of the algorithm, and the canonical order is
/// ascending item id, so the order the pool arrived in is not part of it.
#[test]
fn a_shuffled_pool_draws_identical_picks() {
    let straight = drawer()
        .generate(COLLECTION, &odds(), &pool(), "deadbeef")
        .expect("a draw");

    let mut shuffled = pool();
    // 7 is coprime with 17, so this is a permutation of the pool rather than a near-sorted one.
    shuffled.sort_by_key(|item| (item.id * 7) % 17);
    let drawn = drawer()
        .generate(COLLECTION, &odds(), &shuffled, "deadbeef")
        .expect("a draw");
    assert_eq!(ids(&straight), ids(&drawn));
    assert_eq!(straight.picks(), drawn.picks());

    let mut reversed = pool();
    reversed.reverse();
    let drawn = drawer()
        .generate(COLLECTION, &odds(), &reversed, "deadbeef")
        .expect("a draw");
    assert_eq!(straight.picks(), drawn.picks());
}

/// Picks come back in slot order, numbered from 0 across the whole draw.
#[test]
fn picks_come_back_in_slot_order() {
    let draw = drawer()
        .generate(COLLECTION, &odds(), &pool(), "deadbeef")
        .expect("a draw");
    let slots: Vec<u64> = draw.picks().iter().map(|p| p.slot).collect();
    assert_eq!(slots, vec![0, 1, 2, 3, 4]);
}

/// A published draw commits to its seed without revealing it: the rendering carries the hash only.
#[test]
fn renderings_expose_the_seed_hash_not_the_seed() {
    let draw = drawer()
        .generate(COLLECTION, &odds(), &pool(), "deadbeef")
        .expect("a draw");
    let rendered = format!("{draw:?}");
    assert!(
        !rendered.contains("deadbeef"),
        "the seed must not be rendered: {rendered}"
    );
    assert!(
        rendered.contains(draw.seed_hash()),
        "the seed hash must be rendered: {rendered}"
    );
}
