//! `receipt-projection` -- the records of a plan/apply cycle, shaped and checked.
//!
//! A cycle wants something of a participant, observes what it is, decides who may act, plans, and
//! applies. Each of those moments becomes one record: a [`Subject`] with its desired and observed
//! state and its authority block; a [`Receipt`] for every outcome, `planned`, `applied` or
//! `failed`, appended and never rewritten; and an [`Activity`] that carries the plan as an `Offer`,
//! the applied receipt as an `Accept`, and a failed apply as a `Reject`.
//!
//! Every record is checked against its contract before it is returned. The crate has no clock and
//! mints no identifier, loads no schema and publishes nothing: the instant, the identifier, the
//! payloads and the actor arrive from the caller, and returning a record is where its work stops
//! (see [Seams](#seams)).
//!
//! # The records
//!
//! | record | fields | contract |
//! |---|---|---|
//! | [`Subject`] | `id`, `platform`, `kind`, `desired{schemaRef,payload}`, `observed?`, `authority`, `receipts?` | `config-subject.schema.json` lines 7-30 |
//! | [`Receipt`] | `at`, `actor`, `action`, `activityRef`, `result?` | `config-subject.schema.json` lines 87-101 |
//! | [`Activity`] | `@context`, `id`, `type`, `actor`, `object`, `published`, `to?`, `<prefix>:result?` | `activity.schema.json` lines 7-50 |
//!
//! Keys serialise sorted, so two records built from the same inputs are byte-identical.
//!
//! # The contract is enforced without a schema engine
//!
//! The reference loads the contract as a JSON Schema document and runs a Draft 2020-12 validator
//! over its output (`receipts.py` lines 39-49, `activities.py` lines 44-58), fetching the document
//! over the network when no local copy exists. Here the contract's rules are implemented in code --
//! required fields, the enumeration of actions and activity types, the identifier pattern, the two
//! payload shapes, the context array's first entry -- and a record that breaks one comes back as
//! [`Code::ContractViolation`] with every failure listed by path. Nothing is read from disk and no
//! socket is opened, which is also what keeps the crate's tests runnable on a host with no network
//! (gotcha 3).
//!
//! # The gotchas this crate fixes
//!
//! 1. **A rejected receipt stayed attached.** The reference appends the receipt and then validates
//!    (`receipts.py` lines 147-148). Measured on the reference: an invalid receipt raises, stays in
//!    `receipts` (length 2 becomes 3), leaves the subject invalid, and every later valid attach is
//!    refused too. [`Projector::attach`] checks the receipt, checks the subject with the receipt
//!    last, and only then returns a new subject; the caller's subject is borrowed, so a refusal
//!    cannot leave anything behind.
//! 2. **Pointer escaping defeated the identifier pattern.** The reference escapes a name as a JSON
//!    Pointer segment (`receipts.py` line 60) but the contract's name class admits no `~`
//!    (`config-subject.schema.json` line 12), so `dir/a` becomes `dir~1a` and `host~01` becomes
//!    `host~001`, and both are refused. This crate does not escape: the name goes in verbatim,
//!    which is injective and keeps a slash, and a name the class cannot hold is refused with
//!    [`Code::NameNotRepresentable`] and a reason (see [`id`]).
//! 3. **Schema loading could reach the network.** See above.
//! 4. **The clock and the identifiers were the machine's.** `at`, `observedAt`, `published` and the
//!    token inside every identifier are supplied by the caller; [`Profile::activity_id`] and
//!    [`Profile::receipt_ref`] render the reference's shapes from a token the caller's own
//!    identifier source produced. Nothing here reads a clock or draws randomness.
//! 5. **An empty scope widened to the default.** The reference's `scope or [...]`
//!    (`receipts.py` line 82) turns an explicit empty list into all three operations, so "nothing
//!    is permitted" becomes "everything is". Here an explicit empty scope stays empty (see
//!    [`Projector::authority`]).
//! 6. **Inputs were aliased.** The reference's returned `desired.payload` *is* the caller's
//!    dictionary -- mutating it afterwards changes a record that was already validated -- and
//!    attaching the same receipt twice stores the same object twice. Here payloads and receipts are
//!    copied into the record, so a record is a value (see [`Projector::config_subject`]).
//! 7. **Formats were not asserted.** The reference's validator is built without a format checker
//!    (`receipts.py` line 69, `activities.py` line 82), so `at: yesterday` and a non-URI
//!    `activityRef`, `actor`, `target` or object reference are all accepted -- and a format checker
//!    would not have helped, because the `date-time` and `uri` assertions come from optional
//!    packages the reference does not depend on. Here the instant's shape is checked ([`time`]) and
//!    every IRI-shaped field must be an absolute URI ([`uri`]).
//! 8. **A success could carry an error, and the summary printed `None`.** The action rule is kept
//!    -- a successful dry run that carries an error is still `planned` -- but the summary leaves an
//!    absent phase out instead of rendering `error_phase=None` (see [`Outcome::summary`]).
//! 9. **The vocabulary was one deployment's.** The identifier root and its second index, the
//!    platform names, the dialect reference, the grant label, the source reference, the actor base
//!    and the context extension are all fields of a caller-supplied [`Profile`] with neutral
//!    defaults (see [`profile`]).
//!
//! # Seams
//!
//! No ambient authority: nothing in this crate reads the environment, opens a socket, touches a
//! file, spawns a process, reads a clock, draws randomness or publishes anything. What stays with
//! the caller:
//!
//! * the schema -- the contract's rules are code here, so there is nothing to load;
//! * the clock -- `at`, `observedAt` and `published` are strings the caller supplies;
//! * the identifiers -- every `id`, `activityRef` and subject identifier is the caller's text;
//! * reconciliation -- the counts, the outcome and the error are what the caller measured;
//! * publishing -- [`Activity`] is returned, and putting it on a bus is the caller's step.
//!
//! # Determinism, and the one place order is meaning
//!
//! `receipts` keeps the order they were attached in, because a receipt array is a sequence of
//! events: [`Projector::attach`] appends and never sorts. Payload arrays keep the caller's order
//! for the same reason. Everything else is a field of the caller's inputs or of the profile, so
//! [`Subject::to_json`], [`Receipt::to_json`] and [`Activity::to_json`] return the same bytes for
//! the same inputs. Records are compared by fields -- presence included -- and a rendered string is
//! never used as a tie-break or as an identity: violations sort by a path of keys and indexes, and
//! the summary is a human-readable field, not a key.
//!
//! # No panics
//!
//! No function in this crate panics on caller input. Every malformed input is a [`Refusal`] with a
//! stable [`Code`], the record checks take every map lookup through an accessor that returns
//! `Option`, and the instant parser reads through a checked accessor.
//!
//! # Dependencies
//!
//! None, runtime or otherwise. The records are JSON-shaped, so the crate carries its own
//! [`Value`] rather than taking a serialiser: [`Value`] is a sorted-key object type with a
//! deterministic rendering, and a caller that already holds `serde_json` values converts at its own
//! boundary instead of this crate depending on one.
//!
//! # Example
//!
//! ```
//! use receipt_projection::{Deployment, Outcome, Profile, Projector, SubjectSpec, Value};
//!
//! fn main() -> Result<(), receipt_projection::Refusal> {
//!     let projector = Projector::new(
//!         Profile::neutral(),
//!         Deployment::new("ops", "grants/ops", "inventory-a"),
//!     )?;
//!
//!     let subject = projector.config_subject(&SubjectSpec::new(
//!         "device",
//!         "host-a",
//!         Value::object([("enabled", Value::Bool(true))]),
//!     ))?;
//!     assert_eq!(subject.id, "urn:diverge:fleet:device:host-a");
//!     assert!(subject.receipts.is_empty());
//!
//!     // The outcome, the instant, the actor and the reference are all the caller's.
//!     let outcome = Outcome::planned("t-1");
//!     let receipt = projector.receipt(
//!         &outcome,
//!         "2026-12-26T10:00:00Z",
//!         &projector.actor(),
//!         &projector.profile().receipt_ref("tok-1"),
//!     )?;
//!
//!     let attached = projector.attach(&subject, &receipt)?;
//!     assert_eq!(attached.receipts.len(), 1);
//!     assert!(subject.receipts.is_empty(), "the caller's subject is untouched");
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

pub mod activity;
pub mod id;
pub mod profile;
pub mod projector;
pub mod receipt;
pub mod refusal;
pub mod subject;
pub mod time;
pub mod uri;
pub mod value;

pub use activity::{
    ACTIVITY_STREAMS, Activity, ActivityObject, ActivitySpec, ActivityType, Annotation, Context,
};
pub use profile::{Deployment, Profile};
pub use projector::Projector;
pub use receipt::{Action, Counts, Failure, Outcome, Receipt};
pub use refusal::{Code, Path, PathSegment, Refusal, Violation};
pub use subject::{Authority, DesiredState, ObservedSpec, ObservedState, Subject, SubjectSpec};
pub use value::{Float, Map, Value};
