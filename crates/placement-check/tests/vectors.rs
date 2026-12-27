//! The pinned vectors: one case per rule and per edge the reference's pattern admitted or refused.
//!
//! Each case carries the reference's answer for the same records in a comment above it, so a
//! reviewer reads the two implementations side by side. Where this crate deviates, the comment says
//! so and the crate documentation says why (deviations 4 and 5).
//!
//! Identifiers are neutral (`net:intranet:a`, `net:host:h1`) and addresses are from the
//! documentation ranges `192.0.2.0/24`, `198.51.100.0/24` and `2001:db8::/32`.

use std::collections::BTreeMap;

use placement_check::{
    Addresses, Allocation, Collection, Finding, Grammar, HostRecord, IdFault, IntranetRecord,
    Rules, check,
};

fn text(value: &str) -> String {
    value.to_owned()
}

fn planes(pairs: &[(&str, &str)]) -> Addresses {
    Addresses::planes(
        pairs
            .iter()
            .map(|(plane, address)| (text(plane), Allocation::new(*address)))
            .collect::<BTreeMap<_, _>>(),
    )
}

fn intranet(id: &str, kind: &str) -> IntranetRecord {
    IntranetRecord::default().with_id(id).with_kind(kind)
}

fn lan(id: &str) -> IntranetRecord {
    intranet(id, "lan").with_root("home.arpa.")
}

fn host(id: &str, intranet: &str, addresses: Addresses) -> HostRecord {
    HostRecord::default()
        .with_id(id)
        .with_intranet(intranet)
        .with_addresses(addresses)
}

/// One pinned case: the records, and every finding this crate answers for them.
struct Case {
    name: &'static str,
    intranets: Vec<IntranetRecord>,
    hosts: Vec<HostRecord>,
    expected: Vec<Finding>,
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            // reference: no findings
            name: "clean",
            intranets: vec![lan("net:intranet:a")],
            hosts: vec![host(
                "net:host:h1",
                "net:intranet:a",
                planes(&[("lan", "192.0.2.1"), ("overlay", "198.51.100.1")]),
            )],
            expected: vec![],
        },
        Case {
            // reference: unknown intranet net:intranet:b
            name: "unknown-intranet",
            intranets: vec![lan("net:intranet:a")],
            hosts: vec![host(
                "net:host:h1",
                "net:intranet:b",
                planes(&[("overlay", "192.0.2.1")]),
            )],
            expected: vec![Finding::UnknownIntranet {
                host: text("net:host:h1"),
                intranet: text("net:intranet:b"),
            }],
        },
        Case {
            // reference: overlay 192.0.2.1 already allocated to the first host
            name: "duplicate-address-on-one-plane",
            intranets: vec![lan("net:intranet:a")],
            hosts: vec![
                host(
                    "net:host:h1",
                    "net:intranet:a",
                    planes(&[("overlay", "192.0.2.1")]),
                ),
                host(
                    "net:host:h2",
                    "net:intranet:a",
                    planes(&[("overlay", "192.0.2.1")]),
                ),
            ],
            expected: vec![Finding::DuplicateAddress {
                intranet: text("net:intranet:a"),
                plane: text("overlay"),
                address: text("192.0.2.1"),
                holders: vec![text("net:host:h1"), text("net:host:h2")],
            }],
        },
        Case {
            // reference: no findings - the plane is part of the key
            name: "same-address-on-two-planes",
            intranets: vec![lan("net:intranet:a")],
            hosts: vec![host(
                "net:host:h1",
                "net:intranet:a",
                planes(&[("lan", "192.0.2.1"), ("overlay", "192.0.2.1")]),
            )],
            expected: vec![],
        },
        Case {
            // reference: no findings - the intranet is part of the key
            name: "same-address-on-two-intranets",
            intranets: vec![lan("net:intranet:a"), lan("net:intranet:b")],
            hosts: vec![
                host(
                    "net:host:h1",
                    "net:intranet:a",
                    planes(&[("overlay", "192.0.2.1")]),
                ),
                host(
                    "net:host:h2",
                    "net:intranet:b",
                    planes(&[("overlay", "192.0.2.1")]),
                ),
            ],
            expected: vec![],
        },
        Case {
            // reference: kind lan must declare default_root_domain: home.arpa.
            name: "lan-intranet-without-a-root",
            intranets: vec![intranet("net:intranet:a", "lan")],
            hosts: vec![],
            expected: vec![Finding::RootNotStandard {
                intranet: text("net:intranet:a"),
                declared: None,
                expected: text("home.arpa."),
            }],
        },
        Case {
            // reference: kind lan must declare default_root_domain: home.arpa.
            name: "lan-intranet-with-another-root",
            intranets: vec![intranet("net:intranet:a", "lan").with_root("example.")],
            hosts: vec![],
            expected: vec![Finding::RootNotStandard {
                intranet: text("net:intranet:a"),
                declared: Some(text("example.")),
                expected: text("home.arpa."),
            }],
        },
        Case {
            // reference: no findings
            name: "lan-intranet-with-the-root",
            intranets: vec![lan("net:intranet:a")],
            hosts: vec![],
            expected: vec![],
        },
        Case {
            // reference: no findings - the kind is not lan
            name: "homelab-intranet-without-a-root",
            intranets: vec![intranet("net:intranet:a", "homelab")],
            hosts: vec![],
            expected: vec![],
        },
        Case {
            // reference: no findings - the kind is not lan
            name: "cloud-intranet-with-a-foreign-root",
            intranets: vec![intranet("net:intranet:a", "cloud").with_root("example.")],
            hosts: vec![],
            expected: vec![],
        },
        Case {
            // reference: no findings - only the exact kind `lan` is checked
            name: "kind-lan-in-capitals",
            intranets: vec![intranet("net:intranet:a", "LAN")],
            hosts: vec![],
            expected: vec![],
        },
        Case {
            // reference: duplicate identifier. This crate also reports the role mismatch the
            // reference never compared: the intranet record's identifier carries the host role
            // (deviation 5).
            name: "duplicate-identifier-across-collections",
            intranets: vec![
                intranet("net:host:same", "cloud"),
                intranet("net:intranet:a", "cloud"),
            ],
            hosts: vec![host(
                "net:host:same",
                "net:intranet:a",
                planes(&[("overlay", "198.51.100.1")]),
            )],
            expected: vec![
                Finding::DuplicateIdentifier {
                    id: text("net:host:same"),
                    records: 2,
                    collections: vec![Collection::Intranet, Collection::Host],
                },
                Finding::RoleMismatch {
                    id: text("net:host:same"),
                    collection: Collection::Intranet,
                },
            ],
        },
        Case {
            // reference: duplicate identifier
            name: "duplicate-host-identifiers",
            intranets: vec![lan("net:intranet:a")],
            hosts: vec![
                host(
                    "net:host:h1",
                    "net:intranet:a",
                    planes(&[("overlay", "198.51.100.1")]),
                ),
                host(
                    "net:host:h1",
                    "net:intranet:a",
                    planes(&[("overlay", "198.51.100.2")]),
                ),
            ],
            expected: vec![Finding::DuplicateIdentifier {
                id: text("net:host:h1"),
                records: 2,
                collections: vec![Collection::Host],
            }],
        },
        Case {
            // reference: non-canonical identifier
            name: "name-in-capitals",
            intranets: vec![intranet("net:intranet:A", "cloud")],
            hosts: vec![],
            expected: vec![Finding::NonCanonicalIdentifier {
                id: text("net:intranet:A"),
                fault: IdFault::Name,
            }],
        },
        Case {
            // reference: non-canonical identifier
            name: "name-starting-with-a-dot",
            intranets: vec![intranet("net:intranet:.a", "cloud")],
            hosts: vec![],
            expected: vec![Finding::NonCanonicalIdentifier {
                id: text("net:intranet:.a"),
                fault: IdFault::Name,
            }],
        },
        Case {
            // reference: non-canonical identifier
            name: "name-starting-with-a-dash",
            intranets: vec![intranet("net:intranet:-a", "cloud")],
            hosts: vec![],
            expected: vec![Finding::NonCanonicalIdentifier {
                id: text("net:intranet:-a"),
                fault: IdFault::Name,
            }],
        },
        Case {
            // reference: no findings - an underscore is inside the name alphabet
            name: "underscore-in-name",
            intranets: vec![intranet("net:intranet:a_b", "cloud")],
            hosts: vec![],
            expected: vec![],
        },
        Case {
            // reference: no findings - a digit may begin a name
            name: "name-starting-with-a-digit",
            intranets: vec![intranet("net:intranet:9a", "cloud")],
            hosts: vec![],
            expected: vec![],
        },
        Case {
            // reference: non-canonical identifier
            name: "unknown-role",
            intranets: vec![intranet("net:network:a", "cloud")],
            hosts: vec![],
            expected: vec![Finding::NonCanonicalIdentifier {
                id: text("net:network:a"),
                fault: IdFault::Role,
            }],
        },
        Case {
            // reference: no findings (measured) - the role is not tied to the collection. This
            // crate reports the mismatch (deviation 5).
            name: "host-identifier-carrying-the-intranet-role",
            intranets: vec![lan("net:intranet:a")],
            hosts: vec![host(
                "net:intranet:h1",
                "net:intranet:a",
                planes(&[("overlay", "198.51.100.1")]),
            )],
            expected: vec![Finding::RoleMismatch {
                id: text("net:intranet:h1"),
                collection: Collection::Host,
            }],
        },
        Case {
            // reference: no findings (measured) - both directions pass there. This crate reports
            // the mismatch (deviation 5).
            name: "intranet-identifier-carrying-the-host-role",
            intranets: vec![intranet("net:host:a", "cloud")],
            hosts: vec![],
            expected: vec![Finding::RoleMismatch {
                id: text("net:host:a"),
                collection: Collection::Intranet,
            }],
        },
        Case {
            // reference: no intranet records, and one failed assertion rather than two findings
            name: "no-intranets-and-one-host",
            intranets: vec![],
            hosts: vec![host(
                "net:host:h1",
                "net:intranet:a",
                planes(&[("overlay", "192.0.2.1")]),
            )],
            expected: vec![
                Finding::NoIntranetRecords,
                Finding::UnknownIntranet {
                    host: text("net:host:h1"),
                    intranet: text("net:intranet:a"),
                },
            ],
        },
        Case {
            // reference: no intranet records
            name: "empty-input",
            intranets: vec![],
            hosts: vec![],
            expected: vec![Finding::NoIntranetRecords],
        },
        Case {
            // reference: no findings (measured: a regex search answers true for a trailing newline
            // where a whole-string match answers false). This crate refuses it (deviation 4).
            name: "trailing-newline-on-an-identifier",
            intranets: vec![intranet("net:intranet:a\n", "lan").with_root("home.arpa.")],
            hosts: vec![],
            expected: vec![Finding::NonCanonicalIdentifier {
                id: text("net:intranet:a\n"),
                fault: IdFault::Name,
            }],
        },
        Case {
            // reference: no findings - addresses are compared as text (deviation 6)
            name: "leading-zero-octet-is-another-key",
            intranets: vec![lan("net:intranet:a")],
            hosts: vec![
                host(
                    "net:host:h1",
                    "net:intranet:a",
                    planes(&[("lan", "192.0.2.1")]),
                ),
                host(
                    "net:host:h2",
                    "net:intranet:a",
                    planes(&[("lan", "192.0.2.01")]),
                ),
            ],
            expected: vec![],
        },
        Case {
            // reference: no findings - two spellings of one address are two keys (deviation 6)
            name: "two-spellings-of-one-ipv6-address",
            intranets: vec![lan("net:intranet:a")],
            hosts: vec![
                host(
                    "net:host:h1",
                    "net:intranet:a",
                    planes(&[("overlay", "2001:db8::1")]),
                ),
                host(
                    "net:host:h2",
                    "net:intranet:a",
                    planes(&[("overlay", "2001:0db8:0:0:0:0:0:1")]),
                ),
            ],
            expected: vec![],
        },
    ]
}

#[test]
fn every_pinned_vector_answers_its_expected_findings() {
    for case in cases() {
        let grammar = Grammar::neutral();
        let findings = check(&case.intranets, &case.hosts, Rules::new(&grammar));
        assert_eq!(
            findings.rows(),
            case.expected.as_slice(),
            "vector {:?} answered {}",
            case.name,
            findings
        );
    }
}

// The table is the contract, so the table's own bookkeeping is checked: every case names itself
// once, so a copy-and-paste duplicate is a failure rather than two cases that pass identically.
#[test]
fn every_vector_case_is_named_once() {
    let mut names: Vec<&str> = cases().iter().map(|case| case.name).collect();
    let total = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), total);
}
