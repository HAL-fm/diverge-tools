//! The four invariants, each ported from one assertion of the reference's placement test.
//!
//! Every test here cites the reference test it came from and says what it covers. The reference
//! cases are written with neutral identifiers and the documentation ranges `192.0.2.0/24` and
//! `198.51.100.0/24`; the reference's own fixtures carried an estate's machine names and LAN
//! addresses and are not reproduced.

use std::collections::BTreeMap;

use placement_check::{
    Addresses, Allocation, Collection, Finding, Findings, Grammar, HostRecord, IdFault,
    IntranetRecord, Rules, check,
};

fn report(intranets: &[IntranetRecord], hosts: &[HostRecord]) -> Findings {
    let grammar = Grammar::neutral();
    check(intranets, hosts, Rules::new(&grammar))
}

fn lan(id: &str) -> IntranetRecord {
    IntranetRecord::default()
        .with_id(id)
        .with_kind("lan")
        .with_root("home.arpa.")
}

fn host(id: &str, intranet: &str, planes: &[(&str, &str)]) -> HostRecord {
    let planes = planes
        .iter()
        .map(|(plane, address)| ((*plane).to_owned(), Allocation::new(*address)))
        .collect::<BTreeMap<_, _>>();
    HostRecord::default()
        .with_id(id)
        .with_intranet(intranet)
        .with_addresses(Addresses::planes(planes))
}

// ported: tests/test_placement.py::test_every_host_names_an_existing_intranet
// covers: the reference's `assertIn(doc["intranet"], intranets)`. A host whose intranet is an
// intranet record's id is clean; a host naming an intranet no record declares is one finding,
// naming the host and the intranet it named.
#[test]
fn every_host_names_an_existing_intranet() {
    let intranets = [lan("net:intranet:a")];

    let known = [host(
        "net:host:h1",
        "net:intranet:a",
        &[("overlay", "198.51.100.1")],
    )];
    assert!(report(&intranets, &known).is_empty());

    let unknown = [host(
        "net:host:h1",
        "net:intranet:b",
        &[("overlay", "198.51.100.1")],
    )];
    assert_eq!(
        report(&intranets, &unknown).rows(),
        [Finding::UnknownIntranet {
            host: String::from("net:host:h1"),
            intranet: String::from("net:intranet:b"),
        }]
    );
}

// ported: tests/test_placement.py::test_addresses_are_unique_within_an_intranet
// covers: the reference's key `(doc["intranet"], plane, allocation["address"])`. Two hosts holding
// one address on one plane of one intranet is one finding naming both holders; the same address on
// two different planes of one intranet, or on one plane of two different intranets, is clean.
#[test]
fn addresses_are_unique_within_an_intranet() {
    let intranets = [lan("net:intranet:a")];

    let twice = [
        host("net:host:h1", "net:intranet:a", &[("overlay", "192.0.2.1")]),
        host("net:host:h2", "net:intranet:a", &[("overlay", "192.0.2.1")]),
    ];
    assert_eq!(
        report(&intranets, &twice).rows(),
        [Finding::DuplicateAddress {
            intranet: String::from("net:intranet:a"),
            plane: String::from("overlay"),
            address: String::from("192.0.2.1"),
            holders: vec![String::from("net:host:h1"), String::from("net:host:h2")],
        }]
    );

    // Two planes of one intranet are two keys.
    let two_planes = [host(
        "net:host:h1",
        "net:intranet:a",
        &[("lan", "192.0.2.1"), ("overlay", "192.0.2.1")],
    )];
    assert!(report(&intranets, &two_planes).is_empty());

    // Two intranets are two keys, even with the same plane and the same address.
    let two_intranets = [lan("net:intranet:a"), lan("net:intranet:b")];
    let across = [
        host("net:host:h1", "net:intranet:a", &[("overlay", "192.0.2.1")]),
        host("net:host:h2", "net:intranet:b", &[("overlay", "192.0.2.1")]),
    ];
    assert!(report(&two_intranets, &across).is_empty());
}

// ported: tests/test_placement.py::test_lan_intranets_standardize_on_home_arpa
// covers: the reference's `assertEqual(doc.get("default_root_domain"), "home.arpa.")` under
// `if doc["kind"] == "lan"`. A lan intranet that declares the root is clean; one that omits it and
// one that declares another root are each one finding, with the declared root carried when there
// is one. Only the exact kind `lan` is checked.
#[test]
fn lan_intranets_standardize_on_the_root() {
    assert!(report(&[lan("net:intranet:a")], &[]).is_empty());

    let absent = [IntranetRecord::default()
        .with_id("net:intranet:a")
        .with_kind("lan")];
    assert_eq!(
        report(&absent, &[]).rows(),
        [Finding::RootNotStandard {
            intranet: String::from("net:intranet:a"),
            declared: None,
            expected: String::from("home.arpa."),
        }]
    );

    let wrong = [IntranetRecord::default()
        .with_id("net:intranet:a")
        .with_kind("lan")
        .with_root("example.")];
    assert_eq!(
        report(&wrong, &[]).rows(),
        [Finding::RootNotStandard {
            intranet: String::from("net:intranet:a"),
            declared: Some(String::from("example.")),
            expected: String::from("home.arpa."),
        }]
    );

    // The root is the caller's to expect: the record that is wrong under the default is clean when
    // the caller expects the root it declares.
    let grammar = Grammar::neutral();
    let findings = check(&wrong, &[], Rules::new(&grammar).with_root("example."));
    assert!(findings.is_empty(), "{findings}");
    assert_eq!(placement_check::DEFAULT_ROOT, "home.arpa.");
}

// ported: tests/test_placement.py::test_ids_are_canonical_and_unique
// covers: the reference's count-versus-distinct check over both collections in one list, and its
// `assertRegex` over the identifier pattern. Intranet and host identifiers share one uniqueness
// set, so two records under one identifier is one finding naming the identifier and how many
// records carry it.
#[test]
fn ids_are_canonical_and_unique() {
    let duplicate_hosts = [
        host(
            "net:host:h1",
            "net:intranet:a",
            &[("overlay", "198.51.100.1")],
        ),
        host(
            "net:host:h1",
            "net:intranet:a",
            &[("overlay", "198.51.100.2")],
        ),
    ];
    assert_eq!(
        report(&[lan("net:intranet:a")], &duplicate_hosts).rows(),
        [Finding::DuplicateIdentifier {
            id: String::from("net:host:h1"),
            records: 2,
            collections: vec![Collection::Host],
        }]
    );

    let non_canonical = [IntranetRecord::default()
        .with_id("net:intranet:A")
        .with_kind("cloud")];
    assert_eq!(
        report(&non_canonical, &[]).rows(),
        [Finding::NonCanonicalIdentifier {
            id: String::from("net:intranet:A"),
            fault: IdFault::Name,
        }]
    );
}
