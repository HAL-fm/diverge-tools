//! The report as a value and as rendered lines: codes, counts, one ASCII line per finding, and
//! text taken from a record escaped rather than printed.

use std::collections::BTreeMap;

use placement_check::{
    Addresses, Allocation, Collection, Field, Finding, Grammar, HostRecord, IdFault,
    IntranetRecord, Problem, Rules, check,
};

fn text(value: &str) -> String {
    value.to_owned()
}

#[test]
fn a_clean_check_renders_as_no_findings() {
    let intranets = [IntranetRecord::default()
        .with_id("net:intranet:a")
        .with_kind("cloud")];
    let grammar = Grammar::neutral();
    let findings = check(&intranets, &[], Rules::new(&grammar));
    assert!(findings.is_empty());
    assert_eq!(findings.len(), 0);
    assert!(findings.codes().is_empty());
    assert!(findings.rows().is_empty());
    assert_eq!(findings.to_string(), "no findings");
}

#[test]
fn every_finding_renders_one_ascii_line() {
    // An identifier with a newline in it is the case that would break a report: it is reported as
    // one line, with the newline escaped.
    let intranets = [
        IntranetRecord::default()
            .with_id("net:intranet:a\nsecond line")
            .with_kind("lan"),
        IntranetRecord::default()
            .with_id("net:intranet:b")
            .with_kind("lan")
            .with_root("ex\u{e9}mple."),
        IntranetRecord::default()
            .with_id("net:network:c")
            .with_kind("cloud"),
        IntranetRecord::default().with_kind("cloud"),
    ];
    let hosts = [
        HostRecord::default()
            .with_id("net:host:h1")
            .with_intranet("net:intranet:b")
            .with_addresses(Addresses::planes(BTreeMap::from([(
                text("overlay\nbad"),
                Allocation::new("192.0.2.1"),
            )]))),
        HostRecord::default()
            .with_id("net:host:h2")
            .with_intranet("net:intranet:b")
            .with_addresses(Addresses::planes(BTreeMap::from([(
                text("overlay\nbad"),
                Allocation::new("192.0.2.1"),
            )]))),
    ];
    let grammar = Grammar::neutral();
    let findings = check(&intranets, &hosts, Rules::new(&grammar));
    assert!(findings.len() >= 5, "{findings}");

    let rendered = findings.to_string();
    assert!(rendered.is_ascii(), "{rendered}");
    assert_eq!(rendered.lines().count(), findings.len() + 1, "{rendered}");
    assert!(rendered.starts_with(&format!("{} finding(s)", findings.len())));
    // The newline is still there in the finding, and escaped in the line.
    assert!(
        findings
            .rows()
            .iter()
            .any(|finding| finding.to_string().contains("\\n")),
        "{rendered}"
    );
}

#[test]
fn a_duplicate_address_renders_its_holders_in_order() {
    let intranets = [IntranetRecord::default()
        .with_id("net:intranet:a")
        .with_kind("cloud")];
    let planes = || {
        Addresses::planes(BTreeMap::from([(
            text("overlay"),
            Allocation::new("192.0.2.1"),
        )]))
    };
    let hosts = [
        HostRecord::default()
            .with_id("net:host:h2")
            .with_intranet("net:intranet:a")
            .with_addresses(planes()),
        HostRecord::default()
            .with_id("net:host:h1")
            .with_intranet("net:intranet:a")
            .with_addresses(planes()),
    ];
    let grammar = Grammar::neutral();
    let findings = check(&intranets, &hosts, Rules::new(&grammar));
    assert_eq!(
        findings.to_string(),
        "1 finding(s)\nnet:intranet:a plane overlay: address 192.0.2.1 is held by \
         net:host:h1, net:host:h2"
    );
}

#[test]
fn a_malformed_record_renders_the_record_and_the_field() {
    let intranets = [IntranetRecord::default()
        .with_id("net:intranet:a")
        .with_kind("cloud")];
    let hosts = [HostRecord::default()
        .with_id("net:host:h1")
        .with_intranet("net:intranet:a")];
    let grammar = Grammar::neutral();
    let findings = check(&intranets, &hosts, Rules::new(&grammar));
    assert_eq!(
        findings.rows(),
        [Finding::MalformedRecord {
            collection: placement_check::Collection::Host,
            id: Some(text("net:host:h1")),
            field: Field::Addresses,
            plane: None,
            problem: Problem::Absent,
        }]
    );
    assert_eq!(
        findings.to_string(),
        "1 finding(s)\nhost record net:host:h1: addresses is absent"
    );
}

#[test]
fn a_record_with_no_identifier_renders_as_one() {
    let intranets = [IntranetRecord::default().with_kind("cloud")];
    let grammar = Grammar::neutral();
    let findings = check(&intranets, &[], Rules::new(&grammar));
    assert_eq!(
        findings.to_string(),
        "2 finding(s)\n\
         no intranet records: no intranet identifier is registered, so every host that names one \
         names an unknown one\n\
         intranet record with no id: id is absent"
    );
}

#[test]
fn every_code_is_the_name_of_its_variant() {
    let findings = [
        Finding::NoIntranetRecords,
        Finding::MalformedRecord {
            collection: placement_check::Collection::Intranet,
            id: None,
            field: Field::Id,
            plane: None,
            problem: Problem::Absent,
        },
        Finding::UnknownIntranet {
            host: text("net:host:h1"),
            intranet: text("net:intranet:a"),
        },
        Finding::DuplicateAddress {
            intranet: text("net:intranet:a"),
            plane: text("overlay"),
            address: text("192.0.2.1"),
            holders: vec![text("net:host:h1")],
        },
        Finding::DuplicateIdentifier {
            id: text("net:host:h1"),
            records: 2,
            collections: vec![Collection::Host],
        },
        Finding::NonCanonicalIdentifier {
            id: text("net:intranet:A"),
            fault: IdFault::Name,
        },
        Finding::RoleMismatch {
            id: text("net:intranet:h1"),
            collection: placement_check::Collection::Host,
        },
        Finding::RootNotStandard {
            intranet: text("net:intranet:a"),
            declared: None,
            expected: text("home.arpa."),
        },
    ];
    assert_eq!(
        findings.iter().map(Finding::code).collect::<Vec<_>>(),
        [
            "no_intranet_records",
            "malformed_record",
            "unknown_intranet",
            "duplicate_address",
            "duplicate_identifier",
            "non_canonical_identifier",
            "role_mismatch",
            "root_not_standard",
        ]
    );
    for finding in &findings {
        let rendered = finding.to_string();
        assert!(rendered.is_ascii(), "{rendered:?}");
        assert_eq!(rendered.lines().count(), 1, "{rendered:?}");
    }
}
