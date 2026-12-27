//! The reference's own answers, pinned exactly.
//!
//! Every value here was produced by running the reference module and is asserted literally, so a
//! change to the crate that moves a draw is a test failure rather than a silently updated
//! expectation.

use seeded_draw::{Drawer, Item, Odds, Slot, TierSet, hash_seed, stream_value};

const COLLECTION: &str = "films-2026-11";
const SEED: &str = "deadbeef";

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

fn drawer() -> Drawer {
    Drawer::new(TierSet::default_tiers())
}

fn picks_of(pool: &[Item]) -> Vec<(u64, u64, String)> {
    drawer()
        .generate(COLLECTION, &odds(), pool, SEED)
        .expect("the reference's own inputs draw")
        .picks()
        .iter()
        .map(|p| (p.slot, p.item_id, p.tier.clone()))
        .collect()
}

/// The five stream values for the reference's own draw, one per slot.
#[test]
fn stream_values_by_slot() {
    let expected: [u64; 5] = [
        5434594244397128191,
        8810760184820132631,
        16407803812916557458,
        17716148293809629058,
        11266610096733129808,
    ];
    for (slot, value) in expected.iter().enumerate() {
        let found = stream_value(SEED, COLLECTION, slot as u64).expect("the pinned inputs draw");
        assert_eq!(found, *value, "stream value for slot {slot}");
    }
}

/// The picks the reference reports, by slot number, item id and tier.
#[test]
fn picks_by_slot() {
    let expected = vec![
        (0, 5, "common".to_owned()),
        (1, 9, "common".to_owned()),
        (2, 6, "common".to_owned()),
        (3, 13, "uncommon".to_owned()),
        (4, 15, "rare".to_owned()),
    ];
    assert_eq!(picks_of(&pool()), expected);
}

/// Order is part of the algorithm: the same pool reversed draws the same picks.
#[test]
fn reversed_pool_draws_the_same_picks() {
    let mut reversed = pool();
    reversed.reverse();
    assert_eq!(picks_of(&reversed), picks_of(&pool()));
}

/// `hex(SHA-256(seed))` of the reference's seed.
#[test]
fn seed_hash_is_pinned() {
    let expected = "2baf1f40105d9501fe319a8ec463fdf4325a2a5df445adf3f572f626253678c9";
    assert_eq!(hash_seed(SEED), expected);

    let draw = drawer()
        .generate(COLLECTION, &odds(), &pool(), SEED)
        .expect("the reference's own inputs draw");
    assert_eq!(draw.seed_hash(), expected);
    assert_eq!(draw.collection(), COLLECTION);
    assert_eq!(draw.algorithm_version(), 1);
}

/// One slot of four rare picks with duplicates allowed, over ids 15 and 16.
///
/// The reference's duplicate vectors were taken with an empty collection name, which is why the
/// collection here is empty rather than the draw above's.
#[test]
fn duplicates_allowed_within_one_slot() {
    let rare = vec![Item::new(15, "rare", 1), Item::new(16, "rare", 1)];
    let odds = Odds::new(Some(4), vec![Slot::allowing_duplicates("rare", 4)]);
    let ids: Vec<u64> = drawer()
        .generate("", &odds, &rare, "x")
        .expect("duplicates are declared")
        .picks()
        .iter()
        .map(|p| p.item_id)
        .collect();
    assert_eq!(ids, vec![15, 15, 15, 16]);
}

/// Two slots: the first may not repeat, the second may. The used set spans both.
#[test]
fn duplicates_allowed_only_in_the_slot_that_declares_them() {
    let rare = vec![Item::new(15, "rare", 1), Item::new(16, "rare", 1)];
    let odds = Odds::new(
        Some(3),
        vec![Slot::new("rare", 2), Slot::allowing_duplicates("rare", 1)],
    );
    let ids: Vec<u64> = drawer()
        .generate("", &odds, &rare, "x")
        .expect("the first slot has two fresh items and the second accepts a repeat")
        .picks()
        .iter()
        .map(|p| p.item_id)
        .collect();
    assert_eq!(ids, vec![15, 16, 15]);
}

/// The same two shapes under the named collection, so both answers are on record.
///
/// The vectors in the story were taken with an empty collection name; under the collection the other
/// vectors use, the reference answers differently. Pinning both means a reader can see which one a
/// given expectation came from, and a future change to the stream cannot quietly satisfy one reading
/// while breaking the other.
#[test]
fn the_duplicate_shapes_answer_differently_under_the_named_collection() {
    let rare = vec![Item::new(15, "rare", 1), Item::new(16, "rare", 1)];

    let one_slot = Odds::new(Some(4), vec![Slot::allowing_duplicates("rare", 4)]);
    let ids: Vec<u64> = drawer()
        .generate(COLLECTION, &one_slot, &rare, "x")
        .expect("duplicates are declared")
        .picks()
        .iter()
        .map(|p| p.item_id)
        .collect();
    assert_eq!(ids, vec![15, 16, 16, 16]);

    let two_slots = Odds::new(
        Some(3),
        vec![Slot::new("rare", 2), Slot::allowing_duplicates("rare", 1)],
    );
    let ids: Vec<u64> = drawer()
        .generate(COLLECTION, &two_slots, &rare, "x")
        .expect("the first slot has two fresh items and the second accepts a repeat")
        .picks()
        .iter()
        .map(|p| p.item_id)
        .collect();
    assert_eq!(ids, vec![15, 16, 16]);
}
