//! The nine behaviours the reference's selection suite pins, ported one for one.
//!
//! Each test names the source test it came from. The citation is deliberately generic: the reference
//! repository is private, so its package and module names are not published here, only the test name
//! and what it covers.

use seeded_draw::{Draw, Drawer, Item, Odds, Refusal, Slot, TierSet};

const COLLECTION: &str = "films-2026-11";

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

fn draw(seed: &str) -> Draw {
    drawer()
        .generate(COLLECTION, &odds(), &pool(), seed)
        .expect("the reference's own inputs draw")
}

fn code(result: Result<Draw, Refusal>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(refusal) => refusal.code(),
    }
}

// ported: selection tests::test_same_seed_same_pulls -- the same inputs give an equal draw
#[test]
fn same_seed_same_picks() {
    let a = draw("deadbeef");
    let b = draw("deadbeef");
    assert_eq!(a, b);
    assert_eq!(a.picks().len(), 5);
}

// ported: selection tests::test_different_seed_different_pulls -- the seed decides the picks
#[test]
fn different_seed_different_picks() {
    let a = draw("deadbeef");
    let b = draw("deadbeee");
    let ids = |draw: &Draw| draw.picks().iter().map(|p| p.item_id).collect::<Vec<_>>();
    assert_ne!(ids(&a), ids(&b));
}

// ported: selection tests::test_no_seed_is_refused -- no seed means no draw, never ambient chance
#[test]
fn empty_seed_is_refused() {
    let refusal = drawer()
        .generate(COLLECTION, &odds(), &pool(), "")
        .expect_err("an empty seed draws nothing");
    assert_eq!(refusal.code(), "no-seed");
    // The control: a one-character seed is enough, so the refusal is about the seed being absent
    // rather than about seeds in general.
    assert!(drawer().generate(COLLECTION, &odds(), &pool(), "s").is_ok());
}

// ported: selection tests, the declared-size case -- the slot counts must sum to the declared
// draw size, and a declaration that disagrees is refused
#[test]
fn odds_must_sum_to_the_declared_size() {
    let bad = Odds::new(
        Some(6),
        vec![
            Slot::new("common", 3),
            Slot::new("uncommon", 1),
            Slot::new("rare", 1),
        ],
    );
    assert_eq!(
        code(drawer().generate(COLLECTION, &bad, &pool(), "s")),
        "odds-invalid"
    );
}

// ported: selection tests::test_empty_pool_is_refused -- a declared slot with no items refuses
#[test]
fn tier_with_no_items_is_refused() {
    let thin: Vec<Item> = pool()
        .into_iter()
        .filter(|item| item.tier != "rare")
        .collect();
    let refusal = drawer()
        .generate(COLLECTION, &odds(), &thin, "s")
        .expect_err("a slot with no items cannot be filled");
    assert_eq!(refusal.code(), "pool-empty");
}

// ported: selection tests::test_no_duplicates_unless_declared -- picks are distinct by default
#[test]
fn no_duplicates_unless_declared() {
    let draw = draw("s");
    let ids: Vec<u64> = draw.picks().iter().map(|p| p.item_id).collect();
    let distinct: std::collections::BTreeSet<u64> = ids.iter().copied().collect();
    assert_eq!(ids.len(), distinct.len());
}

// ported: selection tests::test_pull_cites_revision -- a pick records the item's revision
#[test]
fn pick_cites_revision() {
    let draw = draw("s");
    assert!(draw.picks().iter().all(|p| p.revision == 1));

    // Strengthened: the reference's pool is all revision 1, which a hardcoded 1 would also pass, so
    // the revision is proved to be read from the item by moving every item to the same other value.
    let moved: Vec<Item> = pool()
        .into_iter()
        .map(|item| Item::new(item.id, item.tier, 7))
        .collect();
    let draw = drawer()
        .generate(COLLECTION, &odds(), &moved, "s")
        .expect("the same inputs draw at another revision");
    assert!(draw.picks().iter().all(|p| p.revision == 7));
}

// ported: selection tests::test_verify_reproduces -- a draw verifies against its own inputs
#[test]
fn verify_reproduces() {
    let draw = draw("s");
    assert!(drawer().verify(&draw, &odds(), &pool()));
}

// ported: selection tests::test_verify_detects_tampering -- a changed pick is voided
#[test]
fn verify_detects_a_tampered_pick() {
    let draw = draw("s");
    let mut picks = draw.picks().to_vec();
    picks[0].item_id = 999;
    let forged = Draw::from_parts(
        draw.collection(),
        "s",
        draw.seed_hash(),
        draw.algorithm_version(),
        picks,
    );
    assert!(!drawer().verify(&forged, &odds(), &pool()));
}
