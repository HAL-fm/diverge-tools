//! Verification: walk the chain from [`GENESIS`] and name every break.
//!
//! The walk is the reference's, in its order and with its literals:
//!
//! 1. entries are sorted by urn before the walk, with a missing urn sorting as the empty string,
//!    so an unnamed row goes first (the sort is stable, so equal urns keep document order);
//! 2. a row whose `prev_hash` is present and differs from the running hash reports its urn, and
//!    the running hash is then recomputed from the row, and a mismatch reports the urn again;
//! 3. the head is compared last, only when nothing before it broke, and a mismatch is reported as
//!    the literal `<head>` - a placeholder, not the head's value;
//! 4. a row with no urn key is reported as the literal `<unnamed>`.
//!
//! Those literals are part of the contract, so [`Break::reported`] reproduces them exactly.
//!
//! # What this walk adds, and why
//!
//! The reference trusted a document it could not read and skipped checks it could not find:
//!
//! - a `prev_hash` that is absent or null skipped the link check, and a `head` that is absent,
//!   null or empty skipped the head check;
//! - `count` was never compared with the number of entries, so a projection that lost its tail
//!   and kept its count was accepted;
//! - entries out of urn order were sorted and accepted, and a duplicate urn was caught only
//!   through the hash of the row that followed it;
//! - a malformed document raised, or was read as an empty chain.
//!
//! Each of those is now a [`Break`] or an [`Error`]. The kinds are separate, because "the link is
//! missing" and "the link points somewhere else" are different faults even when both name the
//! same urn.
//!
//! # What this walk still cannot do
//!
//! A chain is a commitment to its *last* hash. A document whose tail and count were rewritten to
//! agree - the last row dropped and `head` set to the row now last - verifies clean here, exactly
//! as it did in the reference, because every row that is present is sound and nothing in the
//! document says how long the chain used to be. A verifier that knows the head it expects must
//! compare it itself:
//!
//! ```text
//! verify(document) is empty AND document's head == the head you already hold
//! ```
//!
//! The count check catches the sloppy version of that rewrite (a tail dropped while `count` was
//! left behind); it cannot catch the careful one. That is a property of a hash chain, not a gap
//! in this crate, and the answer is a caller that remembers the head: a manifest that is expected
//! to grow is compared forward, never rebuilt and re-verified.

use std::collections::BTreeMap;
use std::fmt;

use crate::chain::{GENESIS, entry_hash};
use crate::document::{Entry, entries, field};
use crate::error::Error;
use crate::value::{Integer, Value};

/// Why a row, a count or a head is reported.
///
/// The first three are the reference's checks; the rest answer the gotchas named in the crate
/// documentation. [`code`](Self::code) is stable; the `Display` text of a [`Break`] is for a log
/// line and is not a contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakKind {
    /// `prev_hash` is present and is not the running hash.
    ///
    /// A `prev_hash` that is not sixty-four lowercase hex characters lands here too, because no
    /// value of that shape can equal the running hash - the check `entry_hash` makes when a
    /// caller seals, made here against the document it was given.
    Link,
    /// `prev_hash` is absent or null, so there is no link to check.
    MissingLink,
    /// The hash recomputed from the row is not the `hash` the row claims.
    Hash,
    /// Entries are not in strictly ascending urn order.
    Order,
    /// Two entries share one urn.
    Duplicate,
    /// `count` is absent, is not an integer, or is not the number of entries.
    Count,
    /// `head` is absent, null, empty, or not text, so there is no head to compare.
    MissingHead,
    /// `head` is text and is not the hash the walk ended on.
    Head,
}

impl BreakKind {
    /// A stable code for this kind of break.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Link => "link",
            Self::MissingLink => "missing_link",
            Self::Hash => "hash",
            Self::Order => "order",
            Self::Duplicate => "duplicate",
            Self::Count => "count",
            Self::MissingHead => "missing_head",
            Self::Head => "head",
        }
    }
}

/// One break: what is wrong, and the urn it is wrong at when a urn identifies it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Break {
    kind: BreakKind,
    urn: Option<String>,
}

impl Break {
    fn named(kind: BreakKind, urn: Option<&str>) -> Self {
        Self {
            kind,
            urn: urn.map(str::to_owned),
        }
    }

    /// What is wrong.
    #[must_use]
    pub fn kind(&self) -> BreakKind {
        self.kind
    }

    /// The urn the break is reported at, when a urn identifies it.
    #[must_use]
    pub fn urn(&self) -> Option<&str> {
        self.urn.as_deref()
    }

    /// The report the reference would return for this break.
    ///
    /// A break at a row with no urn is the literal `<unnamed>`, because a placeholder is what the
    /// reference reported and a placeholder is all this crate can honestly offer; the head
    /// comparison is the literal `<head>` for the same reason. The kinds this crate added have
    /// placeholders of their own - `<count>` and `<missing-head>` - so that no report can be
    /// mistaken for a urn that a document actually contained.
    #[must_use]
    pub fn reported(&self) -> String {
        match self.kind {
            BreakKind::Head => String::from("<head>"),
            BreakKind::MissingHead => String::from("<missing-head>"),
            BreakKind::Count => String::from("<count>"),
            _ => self
                .urn
                .clone()
                .unwrap_or_else(|| String::from("<unnamed>")),
        }
    }
}

impl fmt::Display for Break {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.reported(), self.kind.code())
    }
}

/// Walk a document's chain from genesis and return every break, in the order the checks run:
/// order, duplicates, the rows in urn order, the count, then the head.
///
/// # Errors
/// A typed refusal for every document shape that cannot be walked at all:
/// [`Error::DocumentNotAnObject`], [`Error::EntriesMissing`], [`Error::EntriesNotAnArray`],
/// [`Error::EntryNotAnObject`], [`Error::UrnNotAString`] - and [`Error::FloatRefused`] or
/// [`Error::TooDeep`] when a body cannot be canonicalised. A malformed document is never read as
/// a sound one and never panics.
pub fn verify(document: &Value) -> Result<Vec<Break>, Error> {
    let entries = entries(document)?;
    let mut breaks: Vec<Break> = Vec::new();

    // Order: a urn that descends from its predecessor in the document's own order is out of
    // place. A duplicate is not reported here unless it also descends; see below.
    for (before, after) in entries.iter().zip(entries.iter().skip(1)) {
        if after.sort_key() < before.sort_key() {
            breaks.push(Break::named(BreakKind::Order, after.urn));
        }
    }

    // Duplicates, one report per urn, in urn order.
    let mut seen: BTreeMap<Option<&str>, usize> = BTreeMap::new();
    for entry in &entries {
        let count = seen.entry(entry.urn).or_insert(0);
        *count = count.saturating_add(1);
    }
    for (urn, count) in &seen {
        if *count > 1 {
            breaks.push(Break::named(BreakKind::Duplicate, *urn));
        }
    }

    // The walk, over entries sorted by urn with a missing urn as the empty string. The sort is
    // stable, so two entries with one urn keep the order the document gave them.
    let mut sorted: Vec<Entry<'_>> = entries.to_vec();
    sorted.sort_by(|left, right| left.sort_key().cmp(right.sort_key()));

    let mut running = String::from(GENESIS);
    for entry in &sorted {
        match entry.prev_hash {
            None | Some(Value::Null) => {
                breaks.push(Break::named(BreakKind::MissingLink, entry.urn));
            }
            Some(Value::Text(prev)) if prev.as_str() == running => {}
            Some(_) => breaks.push(Break::named(BreakKind::Link, entry.urn)),
        }
        let hash = entry_hash(&running, &row_payload(entry.urn, entry.body))?;
        match entry.hash {
            Some(Value::Text(claimed)) if claimed.as_str() == hash => {}
            _ => breaks.push(Break::named(BreakKind::Hash, entry.urn)),
        }
        running = hash;
    }

    // The count, which the reference never read.
    let counted = matches!(
        field(document, "count"),
        Some(Value::Integer(number)) if *number == Integer::from_usize(entries.len())
    );
    if !counted {
        breaks.push(Break::named(BreakKind::Count, None));
    }

    // The head, gated as the reference gated it: the comparison is made only when nothing before
    // it broke, so a document that is already unsound is not also told its head is wrong.
    match field(document, "head").and_then(Value::as_text) {
        Some(head) if !head.is_empty() => {
            if breaks.is_empty() && head != running.as_str() {
                breaks.push(Break::named(BreakKind::Head, None));
            }
        }
        _ => breaks.push(Break::named(BreakKind::MissingHead, None)),
    }

    Ok(breaks)
}

/// The payload a row is hashed over: its urn (or null when it has none) and its body (or null).
fn row_payload(urn: Option<&str>, body: Option<&Value>) -> Value {
    Value::object([
        ("urn", urn.map_or(Value::Null, Value::text)),
        ("body", body.cloned().unwrap_or(Value::Null)),
    ])
}
