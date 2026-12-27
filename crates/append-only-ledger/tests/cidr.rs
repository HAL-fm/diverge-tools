//! The IPv4 arithmetic, walked to both ends of the prefix range.
//!
//! The crate owns this arithmetic, so these tests are the ones that would catch a library doing it
//! for it - or a `u32` shift by 32, which panics in a debug build (every `cargo test` here) and
//! answers zero in a release build. A `/0` block, a `/31` holding two addresses and a `/32` holding
//! one are the three shapes that go wrong first, so each is asserted twice: from the block, and from
//! a pool built over it.

use std::net::Ipv4Addr;

use append_only_ledger::{Cidr, Pool, Refusal};

fn block(text: &str) -> Cidr {
    Cidr::parse(text).unwrap_or_else(|error| panic!("{text}: {error}"))
}

#[test]
fn prefix_zero_counts_every_address() {
    let everything = block("0.0.0.0/0");
    assert_eq!(everything.addresses(), 4_294_967_296);
    assert_eq!(everything.mask(), 0, "the mask of /0 has no one bits");
    assert_eq!(everything.network(), Ipv4Addr::new(0, 0, 0, 0));
    assert_eq!(everything.broadcast(), Ipv4Addr::new(255, 255, 255, 255));
    assert!(everything.contains(Ipv4Addr::new(10, 200, 0, 1)));
    assert!(everything.contains(Ipv4Addr::new(255, 255, 255, 255)));
}

#[test]
fn a_slash_31_holds_two_addresses_and_a_slash_32_holds_one() {
    let pair = block("10.0.0.0/31");
    assert_eq!(pair.addresses(), 2, "both addresses of a /31 are usable");
    assert_eq!(pair.network(), Ipv4Addr::new(10, 0, 0, 0));
    assert_eq!(pair.broadcast(), Ipv4Addr::new(10, 0, 0, 1));
    assert!(pair.contains(Ipv4Addr::new(10, 0, 0, 0)));
    assert!(pair.contains(Ipv4Addr::new(10, 0, 0, 1)));
    assert!(!pair.contains(Ipv4Addr::new(10, 0, 0, 2)));

    let single = block("10.0.0.1/32");
    assert_eq!(single.addresses(), 1);
    assert_eq!(single.network(), Ipv4Addr::new(10, 0, 0, 1));
    assert_eq!(single.broadcast(), single.network());
}

#[test]
fn every_prefix_length_has_an_exact_mask_and_count() {
    // The walk itself is the shift test: a mask computed by shifting a `u32` by 32 panics here, in
    // a debug build, at the very first iteration.
    for prefix_len in 0..=32u8 {
        let mask = append_only_ledger::mask(prefix_len);
        assert_eq!(
            u32::from(prefix_len),
            mask.count_ones(),
            "the mask of /{prefix_len} has the wrong number of one bits"
        );
        assert_eq!(
            32 - u32::from(prefix_len),
            (!mask).count_ones(),
            "the mask of /{prefix_len} has the wrong number of zero bits"
        );
        assert_eq!(
            1u64 << (32 - u32::from(prefix_len)),
            append_only_ledger::addresses(prefix_len),
            "the count of /{prefix_len}"
        );
    }
    assert_eq!(append_only_ledger::mask(32), u32::MAX);
    assert_eq!(append_only_ledger::addresses(32), 1);
    assert_eq!(append_only_ledger::addresses(0), 4_294_967_296);
}

#[test]
fn a_pool_of_one_slot_is_exact_at_every_end_of_the_range() {
    // A /0 pool cut into /0 slots: one slot, the whole space.
    let everything = Pool::parse("0.0.0.0/0", 0).expect("a pool");
    assert_eq!(everything.slots(), 1);
    assert_eq!(
        everything.slot(0).expect("the only slot").to_string(),
        "0.0.0.0/0"
    );
    assert!(
        everything.slot(1).is_err(),
        "one slot, and index 1 is outside it"
    );

    // A /0 pool cut into /32 slots: 4294967296 slots, the last of them the last address.
    let every_address = Pool::parse("0.0.0.0/0", 32).expect("a pool");
    assert_eq!(every_address.slots(), 4_294_967_296);
    assert_eq!(
        every_address.slot(0).expect("the first slot").to_string(),
        "0.0.0.0/32"
    );
    let last = every_address.slots() - 1;
    assert_eq!(
        every_address.slot(last).expect("the last slot").to_string(),
        "255.255.255.255/32"
    );
    let error = every_address
        .slot(every_address.slots())
        .expect_err("one past the last slot");
    assert_eq!(error.code(), "pool_exhausted");
    match error {
        Refusal::PoolExhausted { slots, .. } => assert_eq!(slots, 4_294_967_296),
        other => panic!("expected an exhaustion, got {other:?}"),
    }

    // A /31 pool cut into /32 slots: two slots, one per address of the /31.
    let halves = Pool::parse("10.0.0.0/31", 32).expect("a pool");
    assert_eq!(halves.slots(), 2);
    assert_eq!(halves.slot(0).expect("a slot").to_string(), "10.0.0.0/32");
    assert_eq!(halves.slot(1).expect("a slot").to_string(), "10.0.0.1/32");
    assert!(halves.slot(2).is_err());

    // A /31 pool of one /31 slot: the block itself.
    let whole = Pool::parse("10.0.0.0/31", 31).expect("a pool");
    assert_eq!(whole.slots(), 1);
    assert_eq!(whole.slot(0).expect("the slot").to_string(), "10.0.0.0/31");

    // A /32 pool of one /32 slot: the single address.
    let one = Pool::parse("10.0.0.7/32", 32).expect("a pool");
    assert_eq!(one.slots(), 1);
    assert_eq!(one.slot(0).expect("the slot").to_string(), "10.0.0.7/32");
    assert!(one.slot(1).is_err());
}

#[test]
fn a_slot_cannot_be_wider_than_the_block_it_comes_from() {
    let error = Pool::parse("10.200.0.0/16", 15).expect_err("a slot wider than its pool");
    assert_eq!(error.code(), "invalid_pool");
    let error = Pool::parse("10.200.0.0/16", 33).expect_err("a prefix above 32");
    assert_eq!(error.code(), "invalid_pool");
    let error = Pool::parse("not-a-block", 24).expect_err("an unreadable block");
    assert_eq!(error.code(), "invalid_pool");
}

#[test]
fn reading_a_block_follows_the_stated_rules() {
    // A bare address is its own single-address block.
    assert_eq!(block("10.200.0.0").to_string(), "10.200.0.0/32");
    // A contiguous netmask is the number of leading bits it sets.
    assert_eq!(
        block("10.200.0.0/255.255.255.0").to_string(),
        "10.200.0.0/24"
    );
    assert_eq!(
        block("10.200.0.0/255.255.255.255").to_string(),
        "10.200.0.0/32"
    );
    // Host bits are refused rather than cleared.
    assert_eq!(
        block_err("10.200.0.1/24").code(),
        "invalid_cidr",
        "host bits are not silently cleared"
    );
    // A netmask that is not one run of leading ones names no prefix.
    assert_eq!(block_err("10.200.0.0/255.0.255.0").code(), "invalid_cidr");
    // Surrounding whitespace is refused, as the reference's parser refused it.
    assert_eq!(block_err(" 10.200.0.0/24 ").code(), "invalid_cidr");
    // An empty prefix position, an over-long prefix and an address that is not a dotted quad.
    assert_eq!(block_err("10.200.0.0/").code(), "invalid_cidr");
    assert_eq!(block_err("10.200.0.0/33").code(), "invalid_cidr");
    assert_eq!(block_err("10.200.0/24").code(), "invalid_cidr");
    assert_eq!(block_err("").code(), "invalid_cidr");
    assert_eq!(block_err("10.200.0.0/24/8").code(), "invalid_cidr");
}

fn block_err(text: &str) -> Refusal {
    match Cidr::parse(text) {
        Ok(cidr) => panic!("{text} was accepted as {cidr}"),
        Err(error) => error,
    }
}

#[test]
fn slot_of_answers_only_for_this_pools_own_slots() {
    let pool = Pool::parse("10.200.0.0/16", 24).expect("a pool");
    assert_eq!(pool.slot_of(block("10.200.0.0/24")), Some(0));
    assert_eq!(pool.slot_of(block("10.200.7.0/24")), Some(7));
    assert_eq!(pool.slot_of(block("10.200.255.0/24")), Some(255));
    // The right size but outside the pool, and the right pool at the wrong size.
    assert_eq!(pool.slot_of(block("10.201.0.0/24")), None);
    assert_eq!(pool.slot_of(block("10.199.255.0/24")), None);
    assert_eq!(pool.slot_of(block("10.200.0.0/25")), None);
    assert_eq!(pool.slot_of(block("10.200.0.0/23")), None);
    // A block whose offset does not land on a slot boundary of a /25-slot pool.
    let quarters = Pool::parse("10.200.0.0/24", 30).expect("a pool");
    assert_eq!(quarters.slot_of(block("10.200.0.4/30")), Some(1));
    assert_eq!(quarters.slot_of(block("10.200.0.8/30")), Some(2));
}

#[test]
fn a_slot_render_and_a_slot_index_are_inverses() {
    for (text, slot_prefix) in [
        ("10.200.0.0/16", 24u8),
        ("0.0.0.0/0", 32),
        ("0.0.0.0/0", 0),
        ("10.0.0.0/31", 32),
        ("10.0.0.7/32", 32),
    ] {
        let pool = Pool::parse(text, slot_prefix).expect("a pool");
        for index in [0u64, 1, 2, 3] {
            if index >= pool.slots() {
                continue;
            }
            let slot = pool.slot(index).expect("a slot");
            assert_eq!(
                pool.slot_of(slot),
                Some(index as u32),
                "{text} /{slot_prefix}"
            );
        }
    }
}
