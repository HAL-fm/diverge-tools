//! Placement invariants a schema cannot express.
//!
//! A record contract can say that a host has an `intranet` and an `addresses` map. It cannot say
//! that the intranet it names exists, that no other host holds the same address on the same plane,
//! that a lan intranet declares the root it is supposed to, or that one identifier means one
//! record. Those are statements about a whole set of records, so they belong to a check that reads
//! the set, not to a schema that reads one record at a time.
//!
//! ```text
//! intranets: [id, kind, root?]        hosts: [id, intranet, addresses{plane: address}]
//!                     \                 /
//!                      \--> four invariants --> findings, sorted
//! ```
//!
//! This crate is that check. It takes both collections, already parsed, plus the identifier grammar
//! and the root a lan intranet is expected to declare, and returns [`Findings`]. It reads no file,
//! opens no socket, reads no clock and no environment, and mutates neither record it was given.
//!
//! # The four invariants
//!
//! | invariant | finding code |
//! |---|---|
//! | every host's `intranet` is some intranet record's `id` | `unknown_intranet` |
//! | `(intranet, plane, address)` is held by one host | `duplicate_address` |
//! | a kind `lan` intranet declares the expected root | `root_not_standard` |
//! | every id is canonical, and both collections share one uniqueness set | `non_canonical_identifier`, `duplicate_identifier`, `role_mismatch` |
//! | no intranet record is registered at all | `no_intranet_records` |
//! | a record could not be read | `malformed_record` |
//!
//! The first four are the reference's four tests, ported assertion for assertion and attributed in
//! `tests/invariants.rs`. The last two are consequences of reporting rather than raising; see
//! deviations 1, 2 and 3.
//!
//! # Reading stays with the caller
//!
//! A record arrives as a value: [`IntranetRecord`] or [`HostRecord`], built field by field, with
//! every field a record may lack kept as absence rather than filled with a default. There is no
//! loader here and no file format. That is deliberate, and it is what makes the malformed case
//! reportable at all: a record whose `addresses` was written as a list has to be expressible for
//! the check to say so ([`Addresses::NotAMap`]).
//!
//! # The vocabulary is the caller's
//!
//! The identifier grammar - a prefix, the role an intranet identifier carries and the role a host
//! identifier carries - is a [`Grammar`], defaulting to `net:intranet:<name>` and `net:host:<name>`.
//! The expected root defaults to [`DEFAULT_ROOT`], `home.arpa.`, which RFC 8375 reserves for a home
//! network: a reserved name, not a deployment's. Nothing about any estate is compiled in, and the
//! tests and vectors use neutral identifiers and the documentation ranges `192.0.2.0/24` and
//! `198.51.100.0/24`.
//!
//! # The report
//!
//! [`Findings`] is sorted by variant and then by field, so the same records in any order answer the
//! same list; [`Finding`] documents the order. A finding carries its fields, never a sentence to be
//! parsed: an identifier, a plane, an address, the identifiers that hold it. [`Finding::code`] is
//! the stable name a consumer routes on, and `Display` renders one ASCII line for a human.
//!
//! # Deviations from the reference
//!
//! Each deviation answers a gotcha, and each has a test that pins the reference's answer beside
//! this crate's.
//!
//! 1. **A record that cannot be read is a finding, not an exception** (`malformed_record`). The
//!    reference read `doc[key]` and iterated `addresses.items()`, so an absent field raised
//!    `KeyError` and an `addresses` that was a list raised `AttributeError`; the raise ended the
//!    whole check, and the records after it were never looked at. Six shapes were measured:
//!    a host without `addresses`, a host without `intranet`, an allocation without `address`, an
//!    intranet without `kind`, an intranet without `id`, and `addresses` written as a list. All six
//!    are [`Finding::MalformedRecord`] here, naming the collection, the identifier when there is
//!    one, and the field; the walk goes on, and the table in [`check`] lists what a record that is
//!    missing one field is still checked for.
//! 2. **Every finding is reported, in a total order.** Each reference test failed on its first bad
//!    record (`self.fail` in the address test, the first assertion that fails in the others), so
//!    every later fault stayed hidden until somebody fixed the first one. Here each pass collects,
//!    [`Findings`] sorts by variant and then by field, and identical findings are reported once.
//!    The order is a property of the findings' content, not of the order the records arrived in.
//! 3. **No intranet records is a finding, and the hosts are still reported.** The reference
//!    asserted the identifier set was non-empty and stopped, so a run over an empty collection said
//!    only that. [`Finding::NoIntranetRecords`] is a finding here, and every host that names an
//!    intranet is reported as [`Finding::UnknownIntranet`] beside it.
//! 4. **An identifier must match the whole of its text.** The reference used a regular-expression
//!    `search`, and in a search `$` also matches just before a final newline, so
//!    `net:intranet:a\n` passed its identifier check (measured: `search` answered true while
//!    `fullmatch` answered false). Here the name is matched over the whole string, `\n` is outside
//!    the name alphabet, and that identifier is [`Finding::NonCanonicalIdentifier`] with
//!    [`IdFault::Name`](crate::IdFault::Name). This is the deviation `tests/gotchas.rs` shows red:
//!    restoring the acceptance makes the test fail.
//! 5. **The role an identifier carries is compared with the collection it is in.** The reference
//!    never compared them: an identifier carrying the `intranet` role passed in a host record, and
//!    an identifier carrying the `host` role passed in an intranet record (measured: both true).
//!    Since the grammar is the caller's and the collection is known, the comparison is stated:
//!    [`Finding::RoleMismatch`]. A caller who does not want it can ignore that code; the vectors
//!    carry both arrangements with the reference's answer beside this crate's.
//! 6. **Addresses are compared as exact strings.** `192.0.2.1` and `192.0.2.01` are different
//!    keys, and so are two spellings of one IPv6 address. That is the reference's behaviour, kept
//!    on purpose: parsing and normalising addresses is a decision about a syntax (IPv4, IPv6, a
//!    name), and this crate was given text. A caller that wants normalisation normalises before it
//!    builds the record, and the finding then names the normalised text.
//! 7. **No estate vocabulary.** The reference's identifier pattern was an estate URN and its
//!    fixtures carried real machine names and LAN addresses. The prefix and both role names are a
//!    [`Grammar`] the caller supplies, the root is an argument, the fixtures and vectors here are
//!    neutral (`net:intranet:a`, `net:host:h1`) and use the documentation ranges.
//!
//! # Determinism
//!
//! Findings are ordered by variant and then by field, and every collection inside a finding (the
//! holders of an address, the collections carrying a duplicate identifier) is sorted. Records are
//! walked in the order they arrive only to gather them: no finding's content or position depends on
//! that order, which `tests/determinism.rs` proves by shuffling both collections and comparing the
//! report. No hash map is iterated, no rendered string is used as a key or an identity, and nothing
//! is counted by arithmetic that could overflow: every number in a finding is a collection length.
//!
//! # Example
//!
//! ```
//! use placement_check::{
//!     Addresses, Allocation, Grammar, HostRecord, IntranetRecord, Rules, check,
//! };
//! use std::collections::BTreeMap;
//!
//! let intranets = [
//!     IntranetRecord::default()
//!         .with_id("net:intranet:a")
//!         .with_kind("lan")
//!         .with_root("home.arpa."),
//!     IntranetRecord::default().with_id("net:intranet:b").with_kind("cloud"),
//! ];
//! let hosts = [
//!     HostRecord::default()
//!         .with_id("net:host:h1")
//!         .with_intranet("net:intranet:a")
//!         .with_addresses(Addresses::planes(BTreeMap::from([(
//!             String::from("overlay"),
//!             Allocation::new("198.51.100.1"),
//!         )]))),
//!     HostRecord::default()
//!         .with_id("net:host:h2")
//!         .with_intranet("net:intranet:missing")
//!         .with_addresses(Addresses::planes(BTreeMap::new())),
//! ];
//!
//! let grammar = Grammar::neutral();
//! let findings = check(&intranets, &hosts, Rules::new(&grammar));
//!
//! assert_eq!(findings.codes(), ["unknown_intranet"]);
//! assert_eq!(
//!     findings.rows(),
//!     [placement_check::Finding::UnknownIntranet {
//!         host: String::from("net:host:h2"),
//!         intranet: String::from("net:intranet:missing"),
//!     }]
//! );
//! ```

#![deny(missing_docs)]

pub mod check;
pub mod finding;
pub mod grammar;
pub mod record;

pub use check::{DEFAULT_ROOT, LAN_KIND, Rules, check};
pub use finding::{Field, Finding, Findings, Problem};
pub use grammar::{Grammar, GrammarFault, IdFault, IdRole, IdVerdict, Segment};
pub use record::{Addresses, Allocation, Collection, HostRecord, IntranetRecord};
