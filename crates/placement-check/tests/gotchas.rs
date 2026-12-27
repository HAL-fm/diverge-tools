//! The gotchas: a record that cannot be read, every finding rather than the first, a trailing
//! newline in an identifier, and the role an identifier carries.
//!
//! Each test says what the reference answered for the same records, measured against the reference's
//! own assertions and, for the pattern, against a regular-expression search and a whole-string
//! match.

use std::collections::BTreeMap;

use placement_check::{
    Addresses, Allocation, Collection, Field, Finding, Findings, Grammar, HostRecord, IdFault,
    IntranetRecord, Problem, Rules, check,
};

fn text(value: &str) -> String {
    value.to_owned()
}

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
        .map(|(plane, address)| (text(plane), Allocation::new(*address)))
        .collect::<BTreeMap<_, _>>();
    HostRecord::default()
        .with_id(id)
        .with_intranet(intranet)
        .with_addresses(Addresses::planes(planes))
}

fn one_plane(plane: &str, address: &str) -> Addresses {
    Addresses::planes(BTreeMap::from([(text(plane), Allocation::new(address))]))
}

fn malformed(
    collection: Collection,
    id: Option<&str>,
    field: Field,
    plane: Option<&str>,
    problem: Problem,
) -> Finding {
    Finding::MalformedRecord {
        collection,
        id: id.map(text),
        field,
        plane: plane.map(text),
        problem,
    }
}

// gotcha 1: the reference read `doc["addresses"]` and raised KeyError out of the test, so one host
// record without addresses stopped the whole check.
#[test]
fn a_host_without_addresses_is_a_finding() {
    let hosts = [HostRecord::default()
        .with_id("net:host:h1")
        .with_intranet("net:intranet:a")];
    // reference: KeyError 'addresses'
    assert_eq!(
        report(&[lan("net:intranet:a")], &hosts).rows(),
        [malformed(
            Collection::Host,
            Some("net:host:h1"),
            Field::Addresses,
            None,
            Problem::Absent
        )]
    );
}

// gotcha 1: the reference read `doc["intranet"]` and raised KeyError out of the test.
#[test]
fn a_host_without_an_intranet_is_a_finding() {
    let hosts = [HostRecord::default()
        .with_id("net:host:h1")
        .with_addresses(one_plane("overlay", "198.51.100.1"))];
    // reference: KeyError 'intranet'
    assert_eq!(
        report(&[lan("net:intranet:a")], &hosts).rows(),
        [malformed(
            Collection::Host,
            Some("net:host:h1"),
            Field::Intranet,
            None,
            Problem::Absent
        )]
    );
}

// gotcha 1: the reference read `allocation["address"]` and raised KeyError out of the test.
#[test]
fn an_allocation_without_an_address_is_a_finding() {
    let addresses = Addresses::planes(BTreeMap::from([(
        text("overlay"),
        Allocation::without_address(),
    )]));
    let hosts = [HostRecord::default()
        .with_id("net:host:h1")
        .with_intranet("net:intranet:a")
        .with_addresses(addresses)];
    // reference: KeyError 'address'
    assert_eq!(
        report(&[lan("net:intranet:a")], &hosts).rows(),
        [malformed(
            Collection::Host,
            Some("net:host:h1"),
            Field::Address,
            Some("overlay"),
            Problem::Absent
        )]
    );
}

// gotcha 1: the reference read `doc["kind"]` and raised KeyError out of the test. The record's
// identifier is still registered, so a host that names this intranet is not also unknown.
#[test]
fn an_intranet_without_a_kind_is_a_finding() {
    let intranets = [IntranetRecord::default().with_id("net:intranet:a")];
    let hosts = [host(
        "net:host:h1",
        "net:intranet:a",
        &[("overlay", "198.51.100.1")],
    )];
    // reference: KeyError 'kind'
    assert_eq!(
        report(&intranets, &hosts).rows(),
        [malformed(
            Collection::Intranet,
            Some("net:intranet:a"),
            Field::Kind,
            None,
            Problem::Absent
        )]
    );
}

// gotcha 1: the reference's identifier set comprehension read `doc["id"]` and raised KeyError out
// of the test. Nothing is registered, so nothing can be named by it - which the second finding
// says, in the words the reference used for an empty collection (gotcha 3).
#[test]
fn an_intranet_without_an_id_is_a_finding() {
    let intranets = [IntranetRecord::default()
        .with_kind("lan")
        .with_root("home.arpa.")];
    // reference: KeyError 'id'
    assert_eq!(
        report(&intranets, &[]).rows(),
        [
            Finding::NoIntranetRecords,
            malformed(Collection::Intranet, None, Field::Id, None, Problem::Absent),
        ]
    );
}

// gotcha 1: the reference iterated `doc["addresses"].items()` and raised AttributeError for a list.
#[test]
fn an_addresses_field_that_is_not_a_map_is_a_finding() {
    let hosts = [HostRecord::default()
        .with_id("net:host:h1")
        .with_intranet("net:intranet:a")
        .with_addresses(Addresses::not_a_map())];
    // reference: AttributeError 'list' object has no attribute 'items'
    assert_eq!(
        report(&[lan("net:intranet:a")], &hosts).rows(),
        [malformed(
            Collection::Host,
            Some("net:host:h1"),
            Field::Addresses,
            None,
            Problem::NotAMap
        )]
    );
}

// gotcha 1, the part that matters: the walk goes on. The reference raised on the first record and
// never looked at the second.
#[test]
fn a_malformed_record_does_not_stop_the_walk() {
    let hosts = [
        HostRecord::default()
            .with_id("net:host:h1")
            .with_intranet("net:intranet:a"),
        host(
            "net:host:h2",
            "net:intranet:missing",
            &[("overlay", "198.51.100.1")],
        ),
    ];
    let findings = report(&[lan("net:intranet:a")], &hosts);
    // reference: KeyError 'addresses' - the unknown intranet was never reached.
    assert_eq!(
        findings.codes(),
        ["malformed_record", "unknown_intranet"],
        "{findings}"
    );
}

// A record with no identifier has no name to report it under, so two records that are unreadable in
// the same way are one fact about the collection, not two.
#[test]
fn two_records_unreadable_in_the_same_way_are_one_finding() {
    let intranets = [
        IntranetRecord::default().with_kind("cloud"),
        IntranetRecord::default().with_kind("cloud"),
    ];
    assert_eq!(
        report(&intranets, &[]).codes(),
        ["no_intranet_records", "malformed_record"]
    );
}

// gotcha 2: the reference's tests each failed on the first bad record - `self.fail` in the address
// test, the first failing assertion in the others - so every later fault stayed hidden. Here all
// four are reported, in the documented order: a record that could not be read, a reference to an
// unknown intranet, an address held twice, and a lan intranet without its root.
#[test]
fn every_fault_is_reported_in_the_documented_order() {
    let intranets = [
        IntranetRecord::default()
            .with_id("net:intranet:a")
            .with_kind("lan"),
        IntranetRecord::default()
            .with_id("net:intranet:b")
            .with_kind("cloud"),
    ];
    let hosts = [
        host("net:host:h1", "net:intranet:a", &[("overlay", "192.0.2.1")]),
        host("net:host:h2", "net:intranet:a", &[("overlay", "192.0.2.1")]),
        host(
            "net:host:h4",
            "net:intranet:missing",
            &[("overlay", "198.51.100.9")],
        ),
        HostRecord::default()
            .with_id("net:host:h3")
            .with_intranet("net:intranet:a"),
    ];
    let findings = report(&intranets, &hosts);
    assert_eq!(
        findings.codes(),
        [
            "malformed_record",
            "unknown_intranet",
            "duplicate_address",
            "root_not_standard",
        ],
        "{findings}"
    );
    // And the content is the content: every holder is named, not only the second one.
    assert_eq!(
        findings.rows().get(2),
        Some(&Finding::DuplicateAddress {
            intranet: text("net:intranet:a"),
            plane: text("overlay"),
            address: text("192.0.2.1"),
            holders: vec![text("net:host:h1"), text("net:host:h2")],
        })
    );
}

// gotcha 4. Measured against the reference's pattern: a regex `search` answers true for
// `net:intranet:a\n` (because `$` also matches just before a final newline) while `fullmatch`
// answers false. The reference used the search, so the trailing newline passed its identifier
// check. This crate matches the whole string and refuses it, and this is the regression test the
// story asks to be shown red: accepting a trailing newline again makes it fail.
#[test]
fn an_identifier_with_a_trailing_newline_is_refused() {
    // reference: no findings - the identifier passed.
    let grammar = Grammar::neutral();
    assert_eq!(
        grammar.classify("net:intranet:a\n"),
        placement_check::IdVerdict::NonCanonical {
            fault: IdFault::Name
        }
    );
    assert!(grammar.classify("net:intranet:a").is_canonical());

    let intranets = [IntranetRecord::default()
        .with_id("net:intranet:a\n")
        .with_kind("lan")
        .with_root("home.arpa.")];
    assert_eq!(
        report(&intranets, &[]).rows(),
        [Finding::NonCanonicalIdentifier {
            id: text("net:intranet:a\n"),
            fault: IdFault::Name,
        }]
    );
}

// gotcha 4, the same rule on a host identifier: the reference accepted it, so a host whose
// identifier carries a newline was registered under a name no other record could spell.
#[test]
fn a_host_identifier_with_a_trailing_newline_is_refused() {
    let hosts = [host(
        "net:host:h1\n",
        "net:intranet:a",
        &[("overlay", "198.51.100.1")],
    )];
    // reference: no findings
    assert_eq!(
        report(&[lan("net:intranet:a")], &hosts).rows(),
        [Finding::NonCanonicalIdentifier {
            id: text("net:host:h1\n"),
            fault: IdFault::Name,
        }]
    );
}

// gotcha 5. Measured against the reference's pattern: an identifier carrying the `intranet` role
// passes in a host record, and the reference never compared the two. This crate does, because the
// grammar is the caller's and the collection a record is in is known.
#[test]
fn the_intranet_role_in_a_host_record_is_reported() {
    let hosts = [host(
        "net:intranet:h1",
        "net:intranet:a",
        &[("overlay", "198.51.100.1")],
    )];
    // reference: no findings (measured: the pattern matched).
    assert_eq!(
        report(&[lan("net:intranet:a")], &hosts).rows(),
        [Finding::RoleMismatch {
            id: text("net:intranet:h1"),
            collection: Collection::Host,
        }]
    );
}

// gotcha 5, the other direction: the reference accepted an intranet record whose identifier carries
// the host role (measured: the pattern matched), and never checked which collection it was in.
#[test]
fn the_host_role_in_an_intranet_record_is_reported() {
    let intranets = [IntranetRecord::default()
        .with_id("net:host:a")
        .with_kind("cloud")];
    // reference: no findings (measured: the pattern matched).
    assert_eq!(
        report(&intranets, &[]).rows(),
        [Finding::RoleMismatch {
            id: text("net:host:a"),
            collection: Collection::Intranet,
        }]
    );
}

// The comparison only reports a mismatch: the identifiers each collection is supposed to carry stay
// clean.
#[test]
fn the_roles_each_collection_carries_are_not_reported() {
    let intranets = [lan("net:intranet:a")];
    let hosts = [host(
        "net:host:h1",
        "net:intranet:a",
        &[("overlay", "198.51.100.1")],
    )];
    assert!(report(&intranets, &hosts).is_empty());
}
