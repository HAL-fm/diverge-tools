//! The four invariants, and the one walk that checks all of them over every record.
//!
//! ```text
//! every host's intranet is an intranet record's id
//! (intranet, plane, address) is held by one host
//! a kind: lan intranet declares the expected default root domain
//! every id is canonical, and intranet and host ids share one uniqueness set
//! ```
//!
//! Each is the assertion of one test in the reference, and each is attributed in
//! `tests/invariants.rs`. What is new is the shape of the answer: one pass over every record,
//! findings collected rather than raised, and the report sorted before it is returned.
//!
//! # What a record that could not be read suppresses
//!
//! A record missing a field is reported and then checked as far as what it did declare allows:
//!
//! | record | missing or malformed | still checked |
//! |---|---|---|
//! | intranet | `id` | nothing: no finding about the record could name it |
//! | intranet | `kind` | its identifier in the shared uniqueness set |
//! | host | `id` | nothing: no finding about the record could name it |
//! | host | `intranet` | its identifier and its canonicality, and any plane that declares no address; an address that is present is not keyed, because a key needs the intranet |
//! | host | `addresses` | its identifier, its canonicality and its intranet |
//! | host | one plane's `address` | every other plane of the same record |
//!
//! That table is the whole of the rule. It exists because a finding has to name what it is about,
//! and a record with no identifier offers no name: the alternative would be a placeholder, and a
//! placeholder is a name two records can share.

use std::collections::{BTreeMap, BTreeSet};

use crate::finding::{Field, Finding, Findings, Problem};
use crate::grammar::{Grammar, IdRole, IdVerdict};
use crate::record::{Addresses, Collection, HostRecord, IntranetRecord};

/// The default root domain a lan intranet is expected to declare.
///
/// `home.arpa.` is the name RFC 8375 reserves for a home network, so it is a value the caller may
/// take as a default rather than an estate's name. It is still an argument: a caller that expects
/// another root passes it to [`Rules::with_root`].
pub const DEFAULT_ROOT: &str = "home.arpa.";

/// The kind whose root domain is checked.
///
/// The comparison is exact: `LAN` is not `lan` and is not checked, which is what the reference's
/// `doc["kind"] == "lan"` did.
pub const LAN_KIND: &str = "lan";

/// The rules a check is run under: the identifier grammar, and the root a lan intranet must declare.
///
/// Nothing here is read from the environment, a file or a clock; both values are the caller's.
#[derive(Debug, Clone, Copy)]
pub struct Rules<'a> {
    grammar: &'a Grammar,
    expected_root: &'a str,
}

impl<'a> Rules<'a> {
    /// The rules under this grammar, expecting [`DEFAULT_ROOT`].
    #[must_use]
    pub const fn new(grammar: &'a Grammar) -> Self {
        Self {
            grammar,
            expected_root: DEFAULT_ROOT,
        }
    }

    /// The same rules expecting another root domain.
    #[must_use]
    pub const fn with_root(self, root: &'a str) -> Self {
        Self {
            grammar: self.grammar,
            expected_root: root,
        }
    }

    /// The grammar identifiers are classified under.
    #[must_use]
    pub const fn grammar(self) -> &'a Grammar {
        self.grammar
    }

    /// The root domain a lan intranet must declare.
    #[must_use]
    pub const fn expected_root(self) -> &'a str {
        self.expected_root
    }
}

/// Check every invariant over both collections, and return every finding.
///
/// The records are read, never written: nothing here mutates them, and the answer is a value.
///
/// ```
/// use placement_check::{
///     Addresses, Allocation, Grammar, HostRecord, IntranetRecord, Rules, check,
/// };
/// use std::collections::BTreeMap;
///
/// let intranets = [IntranetRecord::default()
///     .with_id("net:intranet:a")
///     .with_kind("lan")
///     .with_root("home.arpa.")];
/// let planes = BTreeMap::from([(String::from("overlay"), Allocation::new("198.51.100.1"))]);
/// let hosts = [HostRecord::default()
///     .with_id("net:host:h1")
///     .with_intranet("net:intranet:a")
///     .with_addresses(Addresses::planes(planes))];
///
/// let grammar = Grammar::neutral();
/// let findings = check(&intranets, &hosts, Rules::new(&grammar));
/// assert!(findings.is_empty());
/// ```
#[must_use]
pub fn check(intranets: &[IntranetRecord], hosts: &[HostRecord], rules: Rules<'_>) -> Findings {
    let mut rows: Vec<Finding> = Vec::new();

    // Every intranet identifier, whether or not it is canonical: the reference's membership set
    // was the raw value of `id`, so a host naming a non-canonical intranet still resolves.
    let mut registered: BTreeSet<&str> = BTreeSet::new();
    // Every identifier with the collection that carries it, multiplicity kept: two records under
    // one identifier is the fact the uniqueness check reports, and a set would erase it.
    let mut identifiers: Vec<(&str, Collection)> = Vec::new();

    let grammar = rules.grammar();

    for record in intranets {
        let Some(id) = record.id() else {
            rows.push(malformed(
                Collection::Intranet,
                None,
                Field::Id,
                None,
                Problem::Absent,
            ));
            continue;
        };
        registered.insert(id);
        identifiers.push((id, Collection::Intranet));
        match grammar.classify(id) {
            IdVerdict::Canonical { role } => {
                if role != IdRole::Intranet {
                    rows.push(Finding::RoleMismatch {
                        id: id.to_owned(),
                        collection: Collection::Intranet,
                    });
                }
            }
            IdVerdict::NonCanonical { fault } => rows.push(Finding::NonCanonicalIdentifier {
                id: id.to_owned(),
                fault,
            }),
        }
        match record.kind() {
            None => rows.push(malformed(
                Collection::Intranet,
                Some(id),
                Field::Kind,
                None,
                Problem::Absent,
            )),
            Some(kind) => {
                if kind == LAN_KIND && record.root() != Some(rules.expected_root()) {
                    rows.push(Finding::RootNotStandard {
                        intranet: id.to_owned(),
                        declared: record.root().map(ToOwned::to_owned),
                        expected: rules.expected_root().to_owned(),
                    });
                }
            }
        }
    }

    // (intranet, plane, address) -> the identifiers holding it.
    let mut allocations: BTreeMap<(&str, &str, &str), Vec<&str>> = BTreeMap::new();

    for record in hosts {
        let Some(id) = record.id() else {
            rows.push(malformed(
                Collection::Host,
                None,
                Field::Id,
                None,
                Problem::Absent,
            ));
            continue;
        };
        identifiers.push((id, Collection::Host));
        match grammar.classify(id) {
            IdVerdict::Canonical { role } => {
                if role != IdRole::Host {
                    rows.push(Finding::RoleMismatch {
                        id: id.to_owned(),
                        collection: Collection::Host,
                    });
                }
            }
            IdVerdict::NonCanonical { fault } => rows.push(Finding::NonCanonicalIdentifier {
                id: id.to_owned(),
                fault,
            }),
        }

        let intranet = record.intranet();
        match intranet {
            None => rows.push(malformed(
                Collection::Host,
                Some(id),
                Field::Intranet,
                None,
                Problem::Absent,
            )),
            Some(intranet) => {
                if !registered.contains(intranet) {
                    rows.push(Finding::UnknownIntranet {
                        host: id.to_owned(),
                        intranet: intranet.to_owned(),
                    });
                }
            }
        }

        match record.addresses() {
            Addresses::Absent => rows.push(malformed(
                Collection::Host,
                Some(id),
                Field::Addresses,
                None,
                Problem::Absent,
            )),
            Addresses::NotAMap => rows.push(malformed(
                Collection::Host,
                Some(id),
                Field::Addresses,
                None,
                Problem::NotAMap,
            )),
            Addresses::Planes(planes) => {
                for (plane, allocation) in planes {
                    match allocation.address() {
                        None => rows.push(malformed(
                            Collection::Host,
                            Some(id),
                            Field::Address,
                            Some(plane.clone()),
                            Problem::Absent,
                        )),
                        Some(address) => {
                            // A key needs the intranet the allocation is on. A record that named
                            // none had that field reported above, and its addresses are therefore
                            // not compared with any other record's.
                            if let Some(intranet) = intranet {
                                allocations
                                    .entry((intranet, plane.as_str(), address))
                                    .or_default()
                                    .push(id);
                            }
                        }
                    }
                }
            }
        }
    }

    // One uniqueness set across both collections.
    let mut carried: BTreeMap<&str, Vec<Collection>> = BTreeMap::new();
    for (id, collection) in &identifiers {
        carried.entry(id).or_default().push(*collection);
    }
    for (id, collections) in carried {
        let records = collections.len();
        if records > 1 {
            let mut distinct = collections;
            distinct.sort();
            distinct.dedup();
            rows.push(Finding::DuplicateIdentifier {
                id: id.to_owned(),
                records,
                collections: distinct,
            });
        }
    }

    for ((intranet, plane, address), mut holders) in allocations {
        holders.sort_unstable();
        holders.dedup();
        if holders.len() > 1 {
            rows.push(Finding::DuplicateAddress {
                intranet: intranet.to_owned(),
                plane: plane.to_owned(),
                address: address.to_owned(),
                holders: holders.into_iter().map(ToOwned::to_owned).collect(),
            });
        }
    }

    if registered.is_empty() {
        rows.push(Finding::NoIntranetRecords);
    }

    Findings::assemble(rows)
}

/// A record that could not be read, named by the field that was wrong.
fn malformed(
    collection: Collection,
    id: Option<&str>,
    field: Field,
    plane: Option<String>,
    problem: Problem,
) -> Finding {
    Finding::MalformedRecord {
        collection,
        id: id.map(ToOwned::to_owned),
        field,
        plane,
        problem,
    }
}
