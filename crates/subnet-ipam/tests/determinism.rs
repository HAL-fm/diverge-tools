//! The ordering rule: the order of the allocated set never reaches a decision.
//!
//! A hash-ordered collection iterates differently between runs, so a port that walked the caller's
//! allocated set would answer differently on two runs over the same data. This crate sorts the set
//! into ascending numeric address order before it looks at it, and these tests prove the invariant
//! by feeding one set in several orders and demanding the identical answer each time.

use std::net::Ipv4Addr;

use subnet_ipam::{IpamError, SubnetIpam};

/// `10.200.<third>.<fourth>`.
fn at(third: u8, fourth: u8) -> Ipv4Addr {
    Ipv4Addr::new(10, 200, third, fourth)
}

/// The same set in four orders, one of which stands in for the order a hash collection would give.
fn orders(set: &[Ipv4Addr]) -> Vec<(&'static str, Vec<Ipv4Addr>)> {
    let mut descending = set.to_vec();
    descending.reverse();

    let mut evens_first = set.to_vec();
    evens_first.sort_by_key(|address| (address.to_bits() % 2, address.to_bits()));

    let mut scattered = set.to_vec();
    scattered.sort_by_key(|address| address.to_bits().wrapping_mul(2_654_435_761) % 7_919);

    vec![
        ("ascending", set.to_vec()),
        ("descending", descending),
        ("evens first", evens_first),
        ("scattered", scattered),
    ]
}

/// A set with a hole at `10.200.0.150` and a second run of addresses in `10.200.1.0/24`.
fn fixture() -> Vec<Ipv4Addr> {
    let mut set: Vec<Ipv4Addr> = (11..=240u8).map(|host| at(0, host)).collect();
    set.retain(|address| *address != at(0, 150));
    set.extend((1..=40u8).map(|host| at(1, host)));
    set
}

#[test]
fn allocation_is_independent_of_the_allocated_order() {
    let ipam = SubnetIpam::new("10.200.0.0/22", 10).expect("a /22 pool");
    let set = fixture();

    let mut answers = Vec::new();
    for (order, allocated) in orders(&set) {
        let address = ipam
            .allocate(&allocated)
            .unwrap_or_else(|error| panic!("{order}: {error}"));
        answers.push((order, address));
    }

    let (_, expected) = answers[0];
    assert_eq!(expected, at(0, 150), "the lowest free host is the hole");
    for (order, address) in &answers {
        assert_eq!(*address, expected, "{order}: the same allocation");
    }
}

#[test]
fn statistics_are_independent_of_the_allocated_order() {
    let ipam = SubnetIpam::new("10.200.0.0/22", 10).expect("a /22 pool");
    let set = fixture();

    let mut figures = Vec::new();
    for (order, allocated) in orders(&set) {
        figures.push((order, ipam.stats(&allocated)));
    }

    let (_, expected) = &figures[0];
    assert_eq!(expected.allocated_hosts, 269, "240 - 11 + 1 - 1 + 40");
    assert_eq!(expected.available_hosts, 1024 - 2 - 10 - 269);
    for (order, stats) in &figures {
        assert_eq!(stats, expected, "{order}: the same statistics");
        assert_eq!(
            stats.utilization_percentage, expected.utilization_percentage,
            "{order}: the same utilisation"
        );
    }
}

#[test]
fn an_exhausted_pool_refuses_identically_in_every_order() {
    let ipam = SubnetIpam::new("192.168.1.0/29", 4).expect("a /29 pool");
    let set = vec![Ipv4Addr::new(192, 168, 1, 6), Ipv4Addr::new(192, 168, 1, 5)];

    let expected = ipam.stats(&set);
    for (order, allocated) in orders(&set) {
        let refusal = ipam
            .allocate(&allocated)
            .expect_err("the pool holds nothing free");
        assert_eq!(refusal.code(), "subnet_exhausted", "{order}");
        assert!(matches!(refusal, IpamError::SubnetExhausted(_)), "{order}");
        let stats = refusal.stats().expect("the figures came with the refusal");
        assert_eq!(*stats, expected, "{order}: the same figures");
    }
}

#[test]
fn a_preferred_refusal_is_independent_of_the_allocated_order() {
    let ipam = SubnetIpam::new("10.200.0.0/24", 10).expect("a /24 pool");
    let mut set = fixture();
    set.push(at(0, 55));

    for (order, allocated) in orders(&set) {
        let refusal = ipam
            .allocate_preferred(&allocated, at(0, 55))
            .expect_err("the address is in the set");
        assert_eq!(refusal.code(), "preferred_already_allocated", "{order}");

        // A free address is honoured, and it is the same address in every order.
        let free = at(0, 250);
        let address = ipam
            .allocate_preferred(&allocated, free)
            .unwrap_or_else(|error| panic!("{order}: {error}"));
        assert_eq!(address, free, "{order}");
    }
}

#[test]
fn repeats_in_the_allocated_slice_are_counted_once() {
    let ipam = SubnetIpam::new("10.200.0.0/22", 10).expect("a /22 pool");
    let set = fixture();

    let mut repeated = Vec::new();
    for address in &set {
        repeated.push(*address);
        repeated.push(*address);
    }
    repeated.reverse();

    assert_eq!(
        ipam.allocate(&repeated).expect("a free host"),
        ipam.allocate(&set).expect("a free host"),
        "a repeated entry is the same allocation"
    );
    assert_eq!(
        ipam.stats(&repeated),
        ipam.stats(&set),
        "a repeated entry is the same set"
    );
}

#[test]
fn allocation_is_the_lowest_free_host_in_every_order() {
    let ipam = SubnetIpam::new("10.200.0.0/24", 10).expect("a /24 pool");

    // Take a scattered selection, then ask: the answer must be the smallest address not in it.
    let set: Vec<Ipv4Addr> = vec![
        at(0, 12),
        at(0, 200),
        at(0, 14),
        at(0, 13),
        at(0, 254),
        at(0, 11),
    ];

    for (order, allocated) in orders(&set) {
        let address = ipam
            .allocate(&allocated)
            .unwrap_or_else(|error| panic!("{order}: {error}"));
        assert_eq!(
            address,
            at(0, 15),
            "{order}: the first hole after the taken run"
        );
    }
}
