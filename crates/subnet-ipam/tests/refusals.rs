//! Every refusal this crate can answer, and the range it will not hand out.
//!
//! The codes asserted here are the crate's routing surface: a consumer matches on `code()` and a
//! log line carries it, so a renamed code fails this test rather than a caller in the dark.

use std::net::Ipv4Addr;

use subnet_ipam::{IpamError, SubnetIpam};

/// `10.200.<third>.<fourth>`.
fn at(third: u8, fourth: u8) -> Ipv4Addr {
    Ipv4Addr::new(10, 200, third, fourth)
}

#[test]
fn every_code_is_distinct_and_names_its_refusal() {
    let pool = SubnetIpam::new("10.200.0.0/24", 10).expect("a /24 pool");
    let taken = [at(0, 55)];
    let small = SubnetIpam::new("10.9.0.0/30", 0).expect("a /30 pool");
    let full = [Ipv4Addr::new(10, 9, 0, 1), Ipv4Addr::new(10, 9, 0, 2)];

    let refusals = [
        SubnetIpam::new("nonsense", 10).expect_err("a malformed block"),
        pool.allocate_preferred(&taken, at(1, 1))
            .expect_err("outside the block"),
        pool.allocate_preferred(&taken, at(0, 0))
            .expect_err("the network address"),
        pool.allocate_preferred(&taken, at(0, 5))
            .expect_err("inside the reserved range"),
        pool.allocate_preferred(&taken, at(0, 55))
            .expect_err("already allocated"),
        small.allocate(&full).expect_err("the pool is full"),
    ];

    let codes: Vec<&str> = refusals.iter().map(IpamError::code).collect();
    assert_eq!(
        codes,
        vec![
            "invalid_cidr",
            "preferred_outside_subnet",
            "preferred_network_or_broadcast",
            "preferred_reserved",
            "preferred_already_allocated",
            "subnet_exhausted",
        ]
    );

    let mut distinct = codes.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), codes.len(), "no two refusals share a code");
}

#[test]
fn a_block_this_crate_cannot_read_is_refused() {
    let cases = [
        "",
        "   ",
        "not-a-cidr",
        "10.200.0.0/33",
        "10.200.0.0/-1",
        "10.200.0.0/",
        "10.200.0.0/255.0.255.0",
        "10.200.0.256/24",
        "1.2.3/24",
    ];

    for case in cases {
        let refusal = SubnetIpam::new(case, 10).expect_err(case);
        assert_eq!(refusal.code(), "invalid_cidr", "{case}");
        assert!(
            refusal.to_string().contains(case.trim()),
            "{case}: the refusal quotes the text it refused"
        );
    }
}

// A deviation, stated: the reference reads an IPv6 block and reports its (enormous) host count,
// because its block type covers both families. This crate is IPv4 by contract and refuses it.
#[test]
fn an_ipv6_block_is_refused_rather_than_approximated() {
    let refusal = SubnetIpam::new("2001:db8::/32", 10).expect_err("not an IPv4 block");
    assert_eq!(refusal.code(), "invalid_cidr");
}

#[test]
fn the_blocks_own_ends_are_never_a_preferred_address() {
    let pool = SubnetIpam::new("10.200.0.0/24", 10).expect("a /24 pool");
    for end in [at(0, 0), at(0, 255)] {
        let refusal = pool
            .allocate_preferred(&[], end)
            .expect_err("an end address names the block, not a node");
        assert_eq!(refusal.code(), "preferred_network_or_broadcast");
    }
}

#[test]
fn a_preferred_address_outside_the_block_names_both() {
    let pool = SubnetIpam::new("10.200.0.0/24", 10).expect("a /24 pool");
    let refusal = pool
        .allocate_preferred(&[], Ipv4Addr::new(192, 168, 1, 50))
        .expect_err("outside the block");
    assert_eq!(refusal.code(), "preferred_outside_subnet");
    let message = refusal.to_string();
    assert!(message.contains("192.168.1.50"), "{message}");
    assert!(message.contains("10.200.0.0/24"), "{message}");
}

#[test]
fn a_reserved_preferred_address_names_the_range() {
    let pool = SubnetIpam::new("10.200.0.0/24", 10).expect("a /24 pool");
    let refusal = pool
        .allocate_preferred(&[], at(0, 10))
        .expect_err("the last reserved host");
    assert_eq!(refusal.code(), "preferred_reserved");
    assert!(refusal.to_string().contains("1-10"), "{refusal}");
}

#[test]
fn an_exhausted_refusal_carries_the_figures() {
    let pool = SubnetIpam::new("10.9.0.0/30", 0).expect("a /30 pool");
    let full = [Ipv4Addr::new(10, 9, 0, 1), Ipv4Addr::new(10, 9, 0, 2)];

    let refusal = pool.allocate(&full).expect_err("nothing is free");
    let stats = refusal.stats().expect("figures with an exhaustion");
    assert_eq!(stats.subnet_cidr, "10.9.0.0/30");
    assert_eq!(stats.total_addresses, 4);
    assert_eq!(stats.total_usable_hosts, 2);
    assert_eq!(stats.allocated_hosts, 2);
    assert_eq!(stats.available_hosts, 0);
    assert_eq!(stats.utilization_percentage, 100.0);
    assert!(stats.is_exhausted());
    assert!(refusal.to_string().contains("completely exhausted"));

    // A refusal that is not an exhaustion carries no figures.
    let refusal = pool
        .allocate_preferred(&full, Ipv4Addr::new(10, 8, 0, 1))
        .expect_err("outside the block");
    assert!(refusal.stats().is_none());
}

#[test]
fn the_reserved_range_is_the_first_hosts_of_the_walk() {
    let pool = SubnetIpam::new("10.200.0.0/24", 10).expect("a /24 pool");
    assert_eq!(pool.reserved_range(), Some((at(0, 1), at(0, 10))));
    assert_eq!(pool.reserved_infrastructure_count(), 10);

    for host in 1..=10u8 {
        assert!(pool.is_reserved(at(0, host)), "10.200.0.{host} is reserved");
    }
    assert!(
        !pool.is_reserved(at(0, 0)),
        "the network address is not a host"
    );
    assert!(!pool.is_reserved(at(0, 11)), "the first free host");
    assert!(!pool.is_reserved(at(1, 1)), "outside the block");

    let open = SubnetIpam::new("10.200.0.0/24", 0).expect("a /24 pool");
    assert_eq!(open.reserved_range(), None);
    assert!(!open.is_reserved(at(0, 1)));

    // A reservation longer than the walk is reported as the walk, never past it.
    let over = SubnetIpam::new("10.200.0.0/24", 500).expect("a /24 pool");
    assert_eq!(over.reserved_range(), Some((at(0, 1), at(0, 254))));
    assert_eq!(over.total_usable_hosts(), 0);

    // A /31's two addresses are both hosts, so both can be reserved.
    let pair = SubnetIpam::new("10.1.0.0/31", 2).expect("a /31 pool");
    assert_eq!(
        pair.reserved_range(),
        Some((Ipv4Addr::new(10, 1, 0, 0), Ipv4Addr::new(10, 1, 0, 1)))
    );
}

#[test]
fn the_block_is_readable_from_its_parts() {
    let pool = SubnetIpam::new("  10.200.17.33/20 ", 10).expect("host bits are cleared");
    assert_eq!(pool.subnet_cidr(), "10.200.16.0/20");
    assert_eq!(pool.network_address(), Ipv4Addr::new(10, 200, 16, 0));
    assert_eq!(pool.broadcast_address(), Ipv4Addr::new(10, 200, 31, 255));
    assert_eq!(pool.prefix_len(), 20);
    assert!(pool.contains(Ipv4Addr::new(10, 200, 16, 0)));
    assert!(pool.contains(Ipv4Addr::new(10, 200, 31, 255)));
    assert!(!pool.contains(Ipv4Addr::new(10, 200, 32, 0)));
}

// The reference's own edge behaviour, kept: a /31 and a /32 have no usable hosts by its count, so
// utilisation reads 100 percent, while the host walk still hands out those addresses when nothing
// is reserved. Reporting both facts is more useful than repairing either.
#[test]
fn a_31_and_a_32_report_no_usable_hosts_and_still_allocate() {
    let pair = SubnetIpam::new("10.1.0.0/31", 0).expect("a /31 pool");
    assert_eq!(pair.total_usable_hosts(), 0);
    assert_eq!(
        pair.allocate(&[]).expect("the first address"),
        Ipv4Addr::new(10, 1, 0, 0)
    );
    assert_eq!(pair.stats(&[]).utilization_percentage, 100.0);

    let single = SubnetIpam::new("10.1.0.1/32", 0).expect("a /32 pool");
    assert_eq!(single.total_usable_hosts(), 0);
    assert_eq!(
        single.allocate(&[]).expect("the only address"),
        Ipv4Addr::new(10, 1, 0, 1)
    );
    assert!(single.allocate(&[Ipv4Addr::new(10, 1, 0, 1)]).is_err());
}
