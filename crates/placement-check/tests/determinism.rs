//! Determinism and purity: the report is a function of the records' content, not of their order,
//! and the records are never touched.

use std::collections::BTreeMap;

use placement_check::{Addresses, Allocation, Grammar, HostRecord, IntranetRecord, Rules, check};

fn text(value: &str) -> String {
    value.to_owned()
}

fn host(id: &str, intranet: &str, plane: &str, address: &str) -> HostRecord {
    HostRecord::default()
        .with_id(id)
        .with_intranet(intranet)
        .with_addresses(Addresses::planes(BTreeMap::from([(
            text(plane),
            Allocation::new(address),
        )])))
}

/// Five intranets and six hosts, with every kind of fault represented, in a fixed order.
fn intranets() -> Vec<IntranetRecord> {
    vec![
        IntranetRecord::default()
            .with_id("net:intranet:a")
            .with_kind("lan"),
        IntranetRecord::default()
            .with_id("net:intranet:b")
            .with_kind("cloud")
            .with_root("example."),
        IntranetRecord::default()
            .with_id("net:intranet:A")
            .with_kind("homelab"),
        IntranetRecord::default().with_kind("cloud"),
        IntranetRecord::default()
            .with_id("net:host:twin")
            .with_kind("cloud"),
    ]
}

fn hosts() -> Vec<HostRecord> {
    vec![
        host("net:host:h1", "net:intranet:a", "overlay", "192.0.2.1"),
        host("net:host:h2", "net:intranet:a", "overlay", "192.0.2.1"),
        host("net:host:h3", "net:intranet:missing", "lan", "192.0.2.9"),
        {
            // A duplicate of the intranet record's identifier.
            host("net:host:twin", "net:intranet:b", "overlay", "198.51.100.4")
        },
        {
            // No addresses: a record that cannot be read.
            HostRecord::default()
                .with_id("net:host:h4")
                .with_intranet("net:intranet:a")
        },
        host("net:host:h5", "net:intranet:a", "lan", "192.0.2.1"),
    ]
}

fn report(intranets: &[IntranetRecord], hosts: &[HostRecord]) -> placement_check::Findings {
    let grammar = Grammar::neutral();
    check(intranets, hosts, Rules::new(&grammar))
}

/// Rotate a slice left by `by`, without slicing: a permutation that is not the identity.
fn rotated<T: Clone>(items: &[T], by: usize) -> Vec<T> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(items.len());
    let mut index = by % items.len();
    for _ in 0..items.len() {
        if let Some(item) = items.get(index) {
            out.push(item.clone());
        }
        index = (index + 1) % items.len();
    }
    out
}

fn reversed<T: Clone>(items: &[T]) -> Vec<T> {
    let mut out = items.to_vec();
    out.reverse();
    out
}

#[test]
fn the_report_does_not_depend_on_the_order_of_either_collection() {
    let baseline = report(&intranets(), &hosts());
    assert!(!baseline.is_empty(), "the fixture has faults to report");

    let intranet_orders = [
        intranets(),
        reversed(&intranets()),
        rotated(&intranets(), 2),
    ];
    let host_orders = [
        hosts(),
        reversed(&hosts()),
        rotated(&hosts(), 3),
        rotated(&hosts(), 5),
    ];

    for intranets in &intranet_orders {
        for hosts in &host_orders {
            assert_eq!(report(intranets, hosts), baseline);
        }
    }
}

#[test]
fn the_rendered_report_does_not_depend_on_order_either() {
    let baseline = report(&intranets(), &hosts()).to_string();
    assert_eq!(
        report(&reversed(&intranets()), &reversed(&hosts())).to_string(),
        baseline
    );
}

#[test]
fn a_duplicate_address_names_its_holders_in_identifier_order() {
    let first = [
        host("net:host:h2", "net:intranet:a", "overlay", "192.0.2.1"),
        host("net:host:h1", "net:intranet:a", "overlay", "192.0.2.1"),
    ];
    let second = [
        host("net:host:h1", "net:intranet:a", "overlay", "192.0.2.1"),
        host("net:host:h2", "net:intranet:a", "overlay", "192.0.2.1"),
    ];
    let intranets = [IntranetRecord::default()
        .with_id("net:intranet:a")
        .with_kind("cloud")];
    assert_eq!(report(&intranets, &first), report(&intranets, &second));
}

#[test]
fn the_input_records_are_not_mutated() {
    let intranets = intranets();
    let hosts = hosts();
    let intranets_before = intranets.clone();
    let hosts_before = hosts.clone();

    let _ = report(&intranets, &hosts);

    assert_eq!(intranets, intranets_before);
    assert_eq!(hosts, hosts_before);
}

#[test]
fn the_same_records_checked_twice_answer_the_same_report() {
    let intranets = intranets();
    let hosts = hosts();
    assert_eq!(report(&intranets, &hosts), report(&intranets, &hosts));
}
