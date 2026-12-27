//! Validate declared artifacts against caller-supplied rules: structure, cross-field consistency,
//! retention vocabulary, and the integrity of pinned contracts.
//!
//! A document says what it is and a contract says what it must be. This crate compares them and
//! returns findings, each with a stable code, each naming where it is and - for a relation - which
//! two fields disagree. Everything arrives as data: the document tree, the rules, the retention
//! vocabulary, the pinned digests and the vendored bytes. Nothing is read from a path, a clock, an
//! environment variable or a socket, so the same inputs give the same report on every host.
//!
//! # The three layers and the fourth job
//!
//! | layer | [`Layer`] | what it decides |
//! |---|---|---|
//! | structure | `schema` | required and optional fields, seven declared types, nested shape, unknown-field policy |
//! | consistency | `consistency` | five relations between fields: equality, ordering, membership, one-of, implication |
//! | retention | `retention` | a class from the caller's vocabulary, where it may be used, and the window |
//! | integrity | `integrity` | a pinned digest that must not drift |
//! | compatibility | `compatibility` | an old contract against a new one, as a list of typed breaks |
//!
//! The four jobs are one report because they answer one question - "does this artifact still hold?" -
//! and a caller that has to read four reports reads none of them. [`Report::refusal`] picks the
//! single finding to report when there are several.
//!
//! # The scope boundary of the schema layer
//!
//! The rule language is small on purpose. One [`Spec`] is a closed tree: fields, each required or
//! optional, each one of seven declared types, nested objects for structure, and one policy for keys
//! it does not declare. [`Relation`] adds five cross-field statements. That is the whole language.
//!
//! It **cannot** express the following, and refuses them at load instead of approximating them:
//!
//! - **`$ref`, or any indirection.** A spec cannot point at another spec. Supporting it would make a
//!   verdict depend on what the caller happened to load beside it, and would make the
//!   compatibility check a comparison of graphs with cycles rather than of trees. A shape two specs
//!   share is written once by the caller and cloned into both, which is a cost paid at construction
//!   and visible in the source that paid it.
//! - **`allOf`, `anyOf`, `oneOf`, `not`, `if`/`then`/`else`.** Composition makes "which rule
//!   produced this finding" ambiguous, and it makes [`backward_compatibility`] undecidable in
//!   general: an intersection can narrow without any single field changing. A contract whose
//!   compatibility cannot be answered is worse than one that is not expressed this way.
//! - **`pattern`, and every regex.** Pattern dialects differ between engines, a pattern that is
//!   nearly right refuses valid documents, and whether a new pattern narrows the old accepted set is
//!   not machine-decidable - the reference reported that arm as "check by hand" rather than answer
//!   it. Here there is no pattern, so the arm does not exist and no report of it can be mistaken for
//!   an answer.
//! - **`format`.** No date-time, email, uri or hostname assertions. A format is a grammar plus a
//!   calendar plus a pile of edge cases; a crate that implemented three of them and passed the rest
//!   through would be the exact fault this crate exists to prevent. If a contract needs two time
//!   values ordered, they are integers, and ordering is the statement made about them.
//! - **Numeric ranges, string lengths, array cardinality, uniqueness.** There is no `minimum`,
//!   `maxLength`, `minItems`, `uniqueItems` or `const`. Ordering between two integer *fields* is what
//!   a relation states; a bound on one field is not expressible.
//! - **Defaults, and therefore any implicit value.** No field here has a default. A default is a
//!   value nobody declared, and a document that omits a field has omitted it.
//! - **Draft versions, inheritance, discriminators.** A [`Spec`] has no version and no `$schema`.
//!   Which contract version a document was written against is the caller's bookkeeping; the one
//!   question this crate answers about two versions is [`backward_compatibility`].
//!
//! Why the boundary is stated rather than faked: a rule language that accepts a keyword it does not
//! apply is worse than one that never had the keyword, because the first reads green. Refusing costs
//! one word per unimplemented construct, at load, quoted back - and turns a silent gap into a
//! sentence someone can act on.
//!
//! # Retention
//!
//! A class names why an artifact is kept; the vocabulary names the classes, which artifact kinds each
//! may be used on, and the one value that means "no class assigned". The vocabulary is data: this
//! crate ships none, has no default and knows no class name. A document that declares no class and a
//! document that declares a class nobody registered are different findings, because one is the
//! artifact's omission and the other is a word with no authority behind it.
//!
//! # Digests without dependencies
//!
//! Verifying a pin needs a hash, and the crate has no dependencies. The digest is **SHA-256,
//! implemented in this crate** against the FIPS 180-4 vectors (`src/sha256.rs`), not a
//! caller-supplied function. The reason is that the identity of a byte string is not the caller's to
//! choose: a digest seam lets a caller pass a function that returns the pinned value for any input,
//! which makes `digest_drift` unreachable while reading exactly like a check that held. The algorithm
//! is also not a parameter of the reference's lock - those digests were written with this one - so a
//! seam could not be checked against them. `tests/vectors/` pins digests produced by the reference
//! implementation, and the vector test recomputes every one of them here.
//!
//! # Determinism
//!
//! Findings order by `(layer, artifact, location, code, detail, named fields)`, every part of it a
//! property of content. No rule index, sequence number or insertion counter appears in [`Finding`].
//! Three consequences, each proved by a test:
//!
//! - permuting the relation list produces the identical report, in the identical order
//!   (`tests/determinism.rs`);
//! - writing a document's keys in a different order produces the identical report, because an object
//!   is a [`BTreeMap`](std::collections::BTreeMap) and not an insertion log;
//! - when several findings exist, [`Report::refusal`] is the least of them, not the first rule that
//!   ran.
//!
//! A load-time refusal is selected the same way, by [`Refusal::rank`] and then by its rendering, so
//! which fault a bad rule set reports never depends on the order the rules were listed in either.
//!
//! # Finding codes
//!
//! | code | layer | what it says |
//! |---|---|---|
//! | `missing_field` | schema | a required field is absent |
//! | `unknown_field` | schema | a field the spec does not declare, under the `refuse` policy |
//! | `wrong_type` | schema | a value is not the declared type; a present-but-empty text is one |
//! | `not_in_set` | schema | a value is not one of a declared closed set |
//! | `equal_mismatch` | consistency | two fields a relation equates disagree |
//! | `ordering_violated` | consistency | a field is greater than the one it must be at most |
//! | `ordering_not_comparable` | consistency | an ordering operand is not an integer |
//! | `membership_violated` | consistency | a value is not in the list another field declares |
//! | `membership_not_comparable` | consistency | a membership operand is not text or a list of text |
//! | `one_of_conflict` | consistency | more than one field of an exactly-one-of relation is declared |
//! | `one_of_absent` | consistency | no field of an exactly-one-of relation is declared |
//! | `implication_violated` | consistency | a premise holds and its conclusion does not |
//! | `implication_not_comparable` | consistency | a premise is a value that is not text |
//! | `retention_absent` | retention | the document declares no retention value |
//! | `retention_unregistered` | retention | the class is not in the vocabulary, or no vocabulary was supplied |
//! | `retention_window_absent` | retention | a classed document records no window |
//! | `retention_kind_absent` | retention | a restricted class on a document with no declared kind |
//! | `retention_not_permitted` | retention | the class is not permitted on this artifact kind |
//! | `retention_marker_not_permitted` | retention | the unclassed marker where a class is required |
//! | `pin_absent` | integrity | an active pin names an artifact that was not supplied |
//! | `digest_drift` | integrity | the bytes do not have the pinned digest |
//! | `field_removed` | compatibility | a field the old contract declared is gone |
//! | `type_retyped` | compatibility | a field's type changed |
//! | `newly_required` | compatibility | a field that was optional, or absent, is now required |
//! | `set_narrowed` | compatibility | a closed set lost members |
//! | `unknown_policy_tightened` | compatibility | unknown fields were ignored and are now refused |
//!
//! # Refusal codes
//!
//! A refusal means no rule judged anything, so it carries no finding:
//!
//! | code | rank | what happened |
//! |---|---|---|
//! | `malformed_document` | 0 | a document identifier that is empty, not printable ASCII or padded with whitespace, or a body that is not an object |
//! | `malformed_field` | 1 | a field name that is not an identifier, or a closed-set member that is empty or not printable ASCII |
//! | `duplicate_field` | 2 | one spec declares a field twice |
//! | `empty_spec` | 3 | a spec declares no field, so it would pass every document |
//! | `empty_set` | 4 | a closed set declares no member, so it would refuse every document |
//! | `unknown_field_type` | 5 | a type word this crate does not implement |
//! | `field_type_needs_operand` | 6 | a structural type word given without its members or nested spec |
//! | `malformed_rule` | 7 | a relation whose operands are not a relation |
//! | `unknown_rule_kind` | 8 | a relation kind this crate does not implement |
//! | `malformed_pin` | 9 | a pin name that is not an identifier |
//! | `duplicate_pin` | 10 | one pin set names an artifact twice |
//! | `duplicate_active_pin` | 11 | one pin set carries two active pins for one artifact |
//! | `malformed_digest` | 12 | a pinned digest that is not 64 lowercase hex digits |
//! | `malformed_class` | 13 | a class name that is not an identifier |
//! | `duplicate_class` | 14 | one vocabulary declares a class twice |
//! | `marker_declared_as_class` | 15 | a vocabulary declares its own marker as a class |
//! | `malformed_vocabulary` | 16 | an unusable marker, or a field mapping naming one field twice |
//!
//! # Deviations from the reference
//!
//! Each of these is a deliberate change, and each has a reason:
//!
//! 1. **No file I/O, no globbing.** The reference discovered artifacts by walking a repository and
//!    reading a configuration file. Here the documents, the rules, the vocabulary and the vendored
//!    bytes are arguments. Reason: a crate that opens paths cannot be replayed, cannot be judged on a
//!    second target, and cannot be tested without a temporary directory. The membership the glob
//!    decided is now the caller's list, which is also the one place it can be reviewed.
//! 2. **A typed spec, not a schema engine.** The reference ran a general JSON-Schema validator. This
//!    crate owns one contract type ([`Spec`]), which is what makes the compatibility check answerable
//!    at all: two specs can be compared field by field, while two schemas of a general engine cannot
//!    without reimplementing the engine. See the scope boundary above for what is lost.
//! 3. **No regex.** The reference's cross-field rule keyed on a pattern with a capture group. Here
//!    the relation is equality between two typed fields, so no pattern language is needed and none is
//!    present. The consequence is honest: a contract that wanted a suffix matched has to say which
//!    field holds the number.
//! 4. **No coercion.** The reference compared the text form of both sides, so the revision `"7"` and
//!    the revision `7` agreed. Here they do not, and a text-or-integer pair is `equal_mismatch` or
//!    `ordering_not_comparable`. Reason: a document whose numeric field is text will surprise its
//!    reader, and the validator's job is to be that reader.
//! 5. **An unjudged relation is recorded, not skipped.** The reference `continue`d past a rule whose
//!    operand was absent. [`Report::unjudged`] names the relation instead. It is not a finding,
//!    because an absent optional field is legitimate; it is a separate answer, because "the relation
//!    held" and "the relation never ran" must not look alike.
//! 6. **A withdrawal, not an exit code.** The reference returned a violation count as a process exit
//!    code. [`Report`] is a value; the caller owns the process. A crate that ends the process cannot
//!    be tested for what it decides, only for what it printed.
//! 7. **Retention is a vocabulary, not a registry file.** The reference had a default path for its
//!    vocabulary and treated a missing file as "unverifiable". Here a vocabulary is data and there is
//!    no default. [`Vocabulary::empty`] is that arm: every declared class is then unregistered and the
//!    finding says no vocabulary was supplied, so the caller's gap and the document's mistake stay
//!    distinct.
//! 8. **A marker is not a class, and the vocabulary may not say it is.**
//!    [`Refusal::MarkerDeclaredAsClass`] refuses the overlap at load. The reference only stated the
//!    rule in prose, and a set that contains its own marker cannot count what is unclassed.
//! 9. **Compatibility is over the typed spec.** The undecidable pattern arm is gone with the pattern
//!    language, and `unknown_policy_tightened` is new: it is the change most likely to turn a green
//!    repository red, and the reference could not see it because it had no such policy.
//! 10. **Superseded pins are not verified.** Kept from the reference, with the reason stated here: a
//!     superseded entry's bytes were replaced by its successor, so hashing them fails by construction.
//!     Its history is verified in the history of the repository that holds it.
//!
//! # Example
//!
//! ```
//! use contract_validate::{
//!     Code, Document, Field, FieldType, Relation, Spec, Validator, Value,
//! };
//!
//! # fn main() -> Result<(), contract_validate::Refusal> {
//! let spec = Spec::new(vec![
//!     Field::required("release", FieldType::Text)?,
//!     Field::required("revision", FieldType::Integer)?,
//!     Field::required("revision_max", FieldType::Integer)?,
//! ])?;
//!
//! let validator = Validator::new(
//!     spec,
//!     vec![Relation::at_most("revision", "revision_max")],
//!     None,
//! )?;
//!
//! let document = Document::new(
//!     "release.json",
//!     Value::object([
//!         ("release", Value::text("chart")),
//!         ("revision", Value::integer(9)),
//!         ("revision_max", Value::integer(7)),
//!     ]),
//! )?;
//!
//! let report = validator.validate(&document);
//! assert_eq!(report.codes(), ["ordering_violated"]);
//! assert_eq!(report.refusal().map(|finding| finding.code()), Some(Code::OrderingViolated));
//! # Ok(())
//! # }
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod finding;
pub mod integrity;
pub mod refusal;
pub mod relation;
pub mod retention;
pub mod schema;
mod sha256;
pub mod value;

pub use finding::{Code, Finding, Layer, Report};
pub use integrity::{
    Break, BreakKind, Pin, PinStatus, Pins, Vendored, backward_compatibility,
    compatibility_findings,
};
pub use refusal::Refusal;
pub use relation::Relation;
pub use retention::{Class, Retention, RetentionFields, Vocabulary};
pub use schema::{Field, FieldType, Spec, UnknownPolicy};
pub use sha256::hex as sha256_hex;
pub use value::{Document, MAX_NAME, Value};

/// The rules a document is judged against: a structural spec, its relations, and - when the
/// deployment has one - a retention vocabulary.
///
/// Each part refuses what it cannot represent as it is built: [`Spec::new`] refuses an empty or
/// duplicated field set, [`FieldType::parse`] refuses a type word, [`Relation::parse`] refuses a rule
/// kind, [`Vocabulary::new`] refuses a duplicated class or a marker declared as one. Constructing a
/// validator is the step at which the whole set is refused together, and what it adds is the relations
/// read as values: every operand must be a field path, and no relation may relate a field to itself.
/// The least fault by [`Refusal::least`] is the one reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Validator {
    spec: Spec,
    relations: Vec<Relation>,
    retention: Option<Retention>,
}

impl Validator {
    /// A validator over `spec`, judging `relations`, and reading retention with `retention` when one
    /// is supplied.
    ///
    /// `None` retention is a deployment with no retention layer: no finding about retention is made,
    /// and no opinion is held. That is a real choice and it is visible at the call site; the
    /// alternative the reference offered - a default vocabulary path - cannot exist in a crate that
    /// opens no path at all.
    ///
    /// # Errors
    ///
    /// The least [`Refusal`] among the relations, by [`Refusal::least`].
    pub fn new(
        spec: Spec,
        relations: Vec<Relation>,
        retention: Option<Retention>,
    ) -> Result<Self, Refusal> {
        let mut faults = Vec::new();
        for relation in &relations {
            faults.extend(relation.faults());
        }
        if let Some(fault) = Refusal::least(faults) {
            return Err(fault);
        }
        Ok(Self {
            spec,
            relations,
            retention,
        })
    }

    /// The structural spec.
    #[must_use]
    pub const fn spec(&self) -> &Spec {
        &self.spec
    }

    /// The relations, in the order they were given. The order cannot reach a finding.
    #[must_use]
    pub fn relations(&self) -> &[Relation] {
        &self.relations
    }

    /// The retention layer, when the deployment supplies one.
    #[must_use]
    pub const fn retention(&self) -> Option<&Retention> {
        self.retention.as_ref()
    }

    /// Judge one document.
    ///
    /// Every layer runs. A finding from one layer never suppresses a finding from another: a document
    /// can be the wrong shape and carry an unregistered class at once, and both are true.
    #[must_use]
    pub fn validate(&self, document: &Document) -> Report {
        let mut findings = Vec::new();
        let mut unjudged = Vec::new();
        let mut unclassed = Vec::new();

        self.spec
            .check(document.id(), document.body(), "", &mut findings);
        for relation in &self.relations {
            relation.check(document.id(), document.body(), &mut findings, &mut unjudged);
        }
        if let Some(retention) = &self.retention {
            retention.check(document, &mut findings, &mut unclassed);
        }

        Report::assemble(findings, unjudged, unclassed)
    }
}

impl fmt::Display for Validator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "validator over {} field(s) and {} relation(s){}",
            self.spec.fields().len(),
            self.relations.len(),
            if self.retention.is_some() {
                ", with retention"
            } else {
                ", with no retention layer"
            }
        )
    }
}
