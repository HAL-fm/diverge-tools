//! What a check found: one variant per invariant, and the report that holds them in order.
//!
//! A finding is not a refusal. It is a statement about records that were read: this host names an
//! intranet no record declares, these two hosts hold one address on one plane, this record could
//! not be read at all. The check goes on after it, so one bad record never hides the next
//! (deviation 1).
//!
//! # Order
//!
//! [`Findings`] is sorted, and the order is a property of the findings' content only:
//!
//! 1. by variant, in the order the variants are declared below - collection-level first, then a
//!    record that could not be read, then a reference to an unknown intranet, then an allocation
//!    held twice, then identity, then the grammar of an identifier, then policy;
//! 2. within a variant, by the variant's fields in the order they are declared.
//!
//! Every key is a field comparison, presence included: an absent identifier sorts before any
//! present one, because `None` sorts before `Some`. No rendered line is a key, and no rendered line
//! is an identity, so two runs over the same records answer the same list whatever order the
//! records arrived in. Identical findings are reported once: two records that are unreadable in the
//! same way are one line in the report.
//!
//! # Rendering
//!
//! One line per finding, ASCII only. Text taken from a record - identifiers, plane names,
//! addresses, roots - is escaped, so a record carrying a newline in an identifier cannot break the
//! report into two lines or smuggle text into it.

use std::fmt;

use crate::grammar::IdFault;
use crate::record::Collection;

/// A field of a placement record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Field {
    /// The record's identifier.
    Id,
    /// An intranet record's kind.
    Kind,
    /// A host record's intranet.
    Intranet,
    /// A host record's addresses.
    Addresses,
    /// One plane's allocation inside a host record's addresses.
    Address,
}

impl Field {
    /// A stable name: `"id"`, `"kind"`, `"intranet"`, `"addresses"` or `"address"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Id => "id",
            Self::Kind => "kind",
            Self::Intranet => "intranet",
            Self::Addresses => "addresses",
            Self::Address => "address",
        }
    }
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What is wrong with a field a record could not supply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Problem {
    /// The field is not there.
    Absent,
    /// The field is there and is not the shape the record contract gives it. Only
    /// [`Field::Addresses`] can carry this: it is the one field whose shape the reference read as a
    /// mapping and then failed on.
    NotAMap,
}

impl Problem {
    /// A stable name: `"absent"` or `"not_a_map"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::NotAMap => "not_a_map",
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One thing a check found.
///
/// The variants are declared in the order findings are listed in; see the module documentation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finding {
    /// No intranet identifier was registered at all - the collection is empty, or no record in it
    /// declares an identifier.
    ///
    /// This is its own finding because it explains every other one: with no intranet to name, every
    /// host that names one names an unknown one. The reference noticed it with a single assertion
    /// (`assertTrue(intranets, "no intranet records")`), which failed before a single host was
    /// looked at, so a run against an empty collection reported the emptiness and nothing about the
    /// hosts that were there. Both are reported here (deviation 3).
    NoIntranetRecords,
    /// A record could not be read, so nothing else is claimed about it.
    ///
    /// The reference raised `KeyError` for an absent field and `AttributeError` for an `addresses`
    /// that was not a mapping, and the raise ended the whole check. Here the record is named, the
    /// field is named, and the walk goes on (deviation 1).
    MalformedRecord {
        /// The collection the record is in.
        collection: Collection,
        /// The record's identifier, when it declares one.
        ///
        /// `None` is the one case in which a finding cannot name its record by identifier: the
        /// record's `id` is the field that is missing. Two such records in one collection are one
        /// finding, because nothing distinguishes them.
        id: Option<String>,
        /// The field that could not be read.
        field: Field,
        /// The plane, when the field is one plane's allocation.
        ///
        /// `Some` exactly when `field` is [`Field::Address`].
        plane: Option<String>,
        /// What is wrong with the field.
        problem: Problem,
    },
    /// A host names an intranet that no intranet record declares.
    ///
    /// The reference's message carried the record's file name; a finding names the host by its
    /// identifier instead, which is what a caller can act on.
    UnknownIntranet {
        /// The host record's identifier.
        host: String,
        /// The intranet it names.
        intranet: String,
    },
    /// One address is allocated more than once on one plane of one intranet.
    ///
    /// The key is the triple `(intranet, plane, address)` compared as exact strings, which is the
    /// reference's key. The same address on two different planes of one intranet is allowed, and
    /// so is the same address on the same plane of two different intranets. The reference failed at
    /// the second holder and its message named the first; every holder is listed here, sorted, so
    /// the finding is the whole conflict rather than its first symptom (deviation 2).
    DuplicateAddress {
        /// The intranet both allocations are on.
        intranet: String,
        /// The plane both allocations are on.
        plane: String,
        /// The address both allocations hold, compared as text.
        address: String,
        /// The identifiers of the hosts that hold it, in identifier order.
        ///
        /// Identifiers, not records: two records under one identifier are one holder, and their
        /// collision is reported as a [`Finding::DuplicateIdentifier`].
        holders: Vec<String>,
    },
    /// One identifier is carried by more than one record.
    ///
    /// Intranet identifiers and host identifiers share one uniqueness set, as they did in the
    /// reference. The reference compared the count to the count of distinct values and failed; the
    /// identifier and the number of records carrying it are reported here.
    DuplicateIdentifier {
        /// The identifier carried more than once.
        id: String,
        /// How many records carry it.
        records: usize,
        /// The collections those records are in, once each, in declaration order.
        collections: Vec<Collection>,
    },
    /// An identifier does not match the caller's grammar.
    ///
    /// The reference's assertion said only that the text did not match its pattern. The part that
    /// failed is reported here, and the match is over the whole string, so an identifier with a
    /// trailing newline is refused (deviation 4).
    NonCanonicalIdentifier {
        /// The identifier as the record wrote it.
        id: String,
        /// The part of it that failed.
        fault: IdFault,
    },
    /// A canonical identifier carries the wrong role for the collection it is in.
    ///
    /// The reference never compared the two: an identifier carrying the `intranet` role passed in a
    /// host record (measured). The roles are the caller's, and the collection a record is in is
    /// known, so the comparison is stated here (deviation 5).
    RoleMismatch {
        /// The identifier.
        id: String,
        /// The collection that carries it.
        collection: Collection,
    },
    /// A lan intranet does not declare the expected default root domain.
    ///
    /// Only a record whose kind is exactly `lan` is checked, as in the reference: a homelab or a
    /// cloud intranet may declare a root or not, and a kind spelled `LAN` is not the kind `lan`.
    /// An absent root and a wrong one are one finding, with `declared` carrying which it was:
    /// presence is a field, and a reader of the report should see it as one.
    RootNotStandard {
        /// The intranet record's identifier.
        intranet: String,
        /// The root the record declares, when it declares one.
        declared: Option<String>,
        /// The root the check was given.
        expected: String,
    },
}

impl Finding {
    /// A stable code for this finding.
    ///
    /// A consumer routes on this string and a log line carries it. A new fault gets a new code;
    /// none is renamed.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoIntranetRecords => "no_intranet_records",
            Self::MalformedRecord { .. } => "malformed_record",
            Self::UnknownIntranet { .. } => "unknown_intranet",
            Self::DuplicateAddress { .. } => "duplicate_address",
            Self::DuplicateIdentifier { .. } => "duplicate_identifier",
            Self::NonCanonicalIdentifier { .. } => "non_canonical_identifier",
            Self::RoleMismatch { .. } => "role_mismatch",
            Self::RootNotStandard { .. } => "root_not_standard",
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoIntranetRecords => f.write_str(
                "no intranet records: no intranet identifier is registered, so every host that \
                 names one names an unknown one",
            ),
            Self::MalformedRecord {
                collection,
                id,
                field,
                plane,
                problem,
            } => {
                let record = record_name(*collection, id.as_deref());
                match (problem, plane) {
                    (Problem::NotAMap, _) => write!(
                        f,
                        "{record}: {field} is present and is not a map of plane to allocation"
                    ),
                    (Problem::Absent, Some(plane)) => {
                        write!(f, "{record}: {field} is absent for plane {}", escape(plane))
                    }
                    (Problem::Absent, None) => write!(f, "{record}: {field} is absent"),
                }
            }
            Self::UnknownIntranet { host, intranet } => write!(
                f,
                "{} names unknown intranet {}",
                escape(host),
                escape(intranet)
            ),
            Self::DuplicateAddress {
                intranet,
                plane,
                address,
                holders,
            } => {
                let mut first = true;
                write!(
                    f,
                    "{} plane {}: address {} is held by ",
                    escape(intranet),
                    escape(plane),
                    escape(address)
                )?;
                for holder in holders {
                    if !first {
                        f.write_str(", ")?;
                    }
                    first = false;
                    f.write_str(&escape(holder))?;
                }
                Ok(())
            }
            Self::DuplicateIdentifier {
                id,
                records,
                collections,
            } => {
                write!(
                    f,
                    "identifier {} is carried by {records} records (",
                    escape(id)
                )?;
                let mut first = true;
                for collection in collections {
                    if !first {
                        f.write_str(", ")?;
                    }
                    first = false;
                    write!(f, "{collection}")?;
                }
                f.write_str(")")
            }
            Self::NonCanonicalIdentifier { id, fault } => write!(
                f,
                "identifier {} is not canonical: its {fault} does not match the grammar",
                escape(id)
            ),
            Self::RoleMismatch { id, collection } => {
                // One of the two roles is the one this collection's identifiers carry; the other
                // is the one this record wrongly carries.
                let carried = match collection {
                    Collection::Host => "the role an intranet identifier carries",
                    Collection::Intranet => "the role a host identifier carries",
                };
                write!(
                    f,
                    "identifier {} carries {carried}, in a {collection} record",
                    escape(id)
                )
            }
            Self::RootNotStandard {
                intranet,
                declared,
                expected,
            } => match declared {
                Some(declared) => write!(
                    f,
                    "{}: kind lan must declare default_root_domain {}, and declares {}",
                    escape(intranet),
                    escape(expected),
                    escape(declared)
                ),
                None => write!(
                    f,
                    "{}: kind lan must declare default_root_domain {}, and declares none",
                    escape(intranet),
                    escape(expected)
                ),
            },
        }
    }
}

/// The findings from one check, in canonical order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Findings {
    rows: Vec<Finding>,
}

impl Findings {
    /// Put findings in canonical order and collapse identical ones.
    ///
    /// A repeat is dropped because two findings that agree on every field are one fact about the
    /// records, not two: the only way to arrive at one is two records that are indistinguishable
    /// in the way they are wrong.
    pub(crate) fn assemble(rows: Vec<Finding>) -> Self {
        let mut rows = rows;
        rows.sort();
        rows.dedup();
        Self { rows }
    }

    /// The findings, in canonical order.
    #[must_use]
    pub fn rows(&self) -> &[Finding] {
        &self.rows
    }

    /// How many findings there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the check found nothing.
    ///
    /// A clean answer is only reachable through records that were read: a record that could not be
    /// read is a finding of its own, so no unreadable record can be mistaken for a sound one.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The stable codes, one per finding, in the same order as [`Findings::rows`].
    #[must_use]
    pub fn codes(&self) -> Vec<&'static str> {
        self.rows.iter().map(Finding::code).collect()
    }
}

impl fmt::Display for Findings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.rows.is_empty() {
            return f.write_str("no findings");
        }
        write!(f, "{} finding(s)", self.rows.len())?;
        for finding in &self.rows {
            write!(f, "\n{finding}")?;
        }
        Ok(())
    }
}

/// Name a record by its collection and its identifier, when it has one.
fn record_name(collection: Collection, id: Option<&str>) -> String {
    match id {
        Some(id) => format!("{collection} record {}", escape(id)),
        None => format!("{collection} record with no id"),
    }
}

/// Render text so one fact stays on one ASCII line.
///
/// An identifier, a plane name, an address or a root comes from a record, and a record can carry a
/// newline, a tab or a non-ASCII character. Escaping keeps a rendered finding one line and ASCII
/// without changing the finding itself.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ' '..='~' => out.push(character),
            other => out.push_str(&format!("\\u{{{:x}}}", u32::from(other))),
        }
    }
    out
}
