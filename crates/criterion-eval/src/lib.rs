//! Version-bearing evaluation standards: the criterion that says what must hold, the evaluation that
//! says whether it did, and the receipt that says which revision judged.
//!
//! A standard that cannot say which revision it is is not a standard. If a criterion is cited as
//! "the fairness criterion", then a later revision silently changes what every past judgement meant:
//! a subject denied in March reads as a subject who would have passed in June, and nobody can tell
//! which of the two happened. So the version travels **inside the identifier** here - a criterion id
//! is `diverge:criterion:<slug>@v<digits>`, and the `criterion` role's own pattern covers the part
//! before the marker - and a criterion document may also declare a `version` field. The two must
//! agree; [`Error::VersionConflict`] is what disagreement produces.
//!
//! # What the crate holds
//!
//! * A [`Criterion`] is a version-bearing standard: a [`Reference`] (an identifier plus the exact
//!   version its marker carries), an optional declared `version` field that must agree with that
//!   marker, a list of named [`Check`]s, and a [`FailureAction`].
//! * An [`Evaluation`] is the answer: one [`CheckOutcome`] per declared check, in declaration order,
//!   a [`Verdict`], and - only when the verdict is `Violated` - the action the criterion declared.
//!   The same criterion bytes and the same readings produce the same evaluation bytes, always.
//! * A [`Receipt`] is the small citable record of one judgement: the criterion id, the **exact
//!   version judged against**, the content address of the standard, the content address of the
//!   evaluation, the verdict, the action, the instant and the evaluator. A reader who finds a receipt
//!   six months later can tell which revision of the standard was applied without asking anybody.
//! * A [`Library`] holds published revisions behind a [`Criteria`] seam. Judging resolves the
//!   reference to the revision the library actually holds - not to "the latest" - so a receipt can
//!   never cite a version that was not the one in hand.
//!
//! # The vocabulary is data
//!
//! Nothing here spells an identifier. [`Rules`] holds a [`naming_profile::Profile`] and the registry
//! derived from it, and every criterion identifier is classified by that registry under the
//! `criterion` role. A deployment that does not share this repository's vocabulary supplies its own
//! profile, and this crate never learns the estate's names. A role the profile does not declare is
//! [`Error::UndeclaredRole`]: a reference that cannot be classified cannot be refused either, and
//! refusing is the point.
//!
//! A slug becomes an identifier through [`Rules::mint`], which normalises what a human typed and then
//! asks the profile whether the result is an identifier. The normalisation only widens what a caller
//! may type; it is not a second grammar.
//!
//! # What fails closed, and why
//!
//! - **No version marker** - [`Error::InvalidCriterion`]. A criterion cited without `@v<digits>` is a
//!   reference a later revision can redefine underneath a past judgement.
//! - **A marker that is not `@v<digits>`** - [`Error::InvalidCriterion`], including a leading zero:
//!   `@v02` and `@v2` would be one version written two ways, and two spellings of one version is how
//!   a content address stops being one address.
//! - **A declared `version` that disagrees with the marker** - [`Error::VersionConflict`], the refusal
//!   this crate exists for. Agreement is not something to infer from whichever field a consumer reads
//!   first.
//! - **A criterion with no checks** - [`Error::NoChecks`]. A criterion that checks nothing is
//!   satisfied by everything and reports `Satisfied` for a subject it never looked at.
//! - **Two checks with one name** - [`Error::DuplicateCheck`]. The name is the reading the check
//!   reads and the label its outcome carries; two outcomes under one label make the evaluation
//!   ambiguous about which one applied.
//! - **An attribute a check reads that the readings do not carry** - [`Error::MissingObservation`].
//!   A check that compares a value cannot be answered by silence, and an evaluation that guessed
//!   would be a verdict with nothing behind it. A check that asks whether an attribute is *present*
//!   is answerable by its absence, and is documented as such in [`Expectation`].
//! - **An expectation or a failure action this crate does not implement** - [`Error::UnknownExpectation`],
//!   [`Error::UnknownFailureAction`]. A check that was skipped still leaves the criterion reporting
//!   `Satisfied`, which is a standard checking less than it says.
//! - **A float anywhere in a criterion or in the readings it read** - [`Error::MalformedValue`].
//!   Canonical bytes exclude the type rather than approximate its text, so a standard or a result
//!   carrying one cannot be cited by digest; it is refused at birth rather than rounded on the way
//!   into a receipt.
//! - **A criterion the library does not hold at that exact version** - [`Error::UnknownCriterion`].
//! - **The same id and version published twice with different bytes** - [`Error::RevisionConflict`].
//!   Publishing identical bytes again is a no-op; a version that means two things makes every receipt
//!   that cites it unreadable.
//! - **An instant that is not RFC 3339** - [`Error::InvalidTimestamp`]. Instants arrive as parameters,
//!   because this crate owns no clock.
//!
//! # Determinism
//!
//! Every signed or hashed document goes through [`canonical_json`]: sorted keys, compact separators,
//! UTF-8, and the two refusals that keep it exactly JCS (floats and non-ASCII keys). An evaluation is
//! a pure function of the criterion's bytes and the readings, so two runs over the same inputs produce
//! the same bytes and the same digest, and a receipt that cites that digest cites an answer that can
//! be reproduced rather than re-argued.
//!
//! # No ambient authority
//!
//! No clock, no environment, no socket, no filesystem, no threads. Instants arrive as parameters and
//! are checked for shape rather than compared; the readings arrive behind the [`Observations`] seam;
//! the revisions arrive behind the [`Criteria`] seam; and the in-memory implementations
//! ([`Observed`], [`Library`]) exist so a test can wire them without one. The crate declares a failure
//! action and never performs it: stopping a subject, escalating to a human or flagging a record is a
//! side effect, and side effects belong to the caller that has them.
//!
//! # Example
//!
//! ```
//! use canonical_json::Value;
//! use criterion_eval::{
//!     Check, Criterion, Expectation, FailureAction, Library, Observed, Rules, Verdict, Version,
//! };
//! use naming_profile::Profile;
//!
//! fn main() -> Result<(), criterion_eval::Error> {
//!     let rules = Rules::new(Profile::default_profile())?;
//!     let reference = rules.mint("latency ceiling", Version::of(1)?)?;
//!     let criterion = Criterion::new(
//!         &rules,
//!         reference,
//!         Some(1),
//!         [Check::new("latency_ms", Expectation::AtMost(250))],
//!         FailureAction::Deny,
//!     )?;
//!
//!     let mut library = Library::new(rules);
//!     library.publish(criterion)?;
//!
//!     let readings = Observed::new().with("latency_ms", Value::Integer(120));
//!     let judged = library.judge(
//!         "diverge:criterion:latency-ceiling@v1",
//!         "2026-12-26T10:00:00Z",
//!         "diverge:participant:ana",
//!         &readings,
//!     )?;
//!     assert_eq!(judged.evaluation.verdict, Verdict::Satisfied);
//!     assert_eq!(judged.receipt.cites(), "diverge:criterion:latency-ceiling@v1");
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

use std::fmt;

use naming_profile::{Profile, Registry, Verdict as NamingVerdict};

mod time;

pub mod check;
pub mod criterion;
pub mod evaluate;
pub mod library;
pub mod receipt;

pub use check::{Check, CheckOutcome, Expectation, Observations, Observed};
pub use criterion::{Criterion, FailureAction, Reference, Version};
pub use evaluate::{Evaluation, Verdict};
pub use library::{Criteria, Judged, Library};
pub use receipt::Receipt;

/// The role a criterion's identifier carries.
pub const CRITERION_ROLE: &str = "criterion";

/// The schema tag a criterion document carries when a deployment does not name one.
pub const SCHEMA: &str = "criterion-eval.criterion/v0";

/// The longest version a marker can carry: nine digits, the same bound the crate that cites criteria
/// elsewhere in this workspace uses, so two tools reading one reference agree on what it says.
pub const MAX_VERSION: u32 = 999_999_999;

/// The vocabulary a deployment judges with: its naming profile and the schema tag its criteria carry.
///
/// A `Rules` owns a [`Profile`] and the [`Registry`] derived from it, so a token is classified by the
/// naming layer rather than by a pattern written here. It is not `Clone`: a registry is a set of
/// compiled patterns, and a caller who needs a second one builds it from the same profile.
#[derive(Debug)]
pub struct Rules {
    profile: Profile,
    registry: Registry,
    schema: String,
}

impl Rules {
    /// Rules for a deployment, carrying the crate's own schema tag.
    ///
    /// # Errors
    ///
    /// [`Error::SchemaViolation`] when the profile's patterns do not compile, or
    /// [`Error::UndeclaredRole`] when it does not declare [`CRITERION_ROLE`]: every document this
    /// crate reads carries a criterion reference, and a deployment that cannot classify one cannot
    /// judge anything.
    pub fn new(profile: Profile) -> Result<Self, Error> {
        Self::with_schema(profile, SCHEMA)
    }

    /// Rules for a deployment that records criteria under its own schema tag.
    ///
    /// The tag is data for the same reason the identifiers are: a deployment that reuses the crate
    /// without renaming anything should still be able to record under a tag that is its own.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for an empty tag, [`Error::SchemaViolation`] for a tag that is not
    /// `<name>/v<digits>`, for a profile whose patterns do not compile, or
    /// [`Error::UndeclaredRole`] when the profile does not declare [`CRITERION_ROLE`].
    pub fn with_schema(profile: Profile, schema: impl Into<String>) -> Result<Self, Error> {
        let schema = schema.into();
        if schema.trim().is_empty() {
            return Err(Error::MissingField("schema"));
        }
        if !is_schema_tag(&schema) {
            return Err(Error::SchemaViolation(format!(
                "schema {schema:?} is not <name>/v<digits>"
            )));
        }
        let registry = profile.to_role_registry().map_err(|error| {
            Error::SchemaViolation(format!(
                "the naming profile's patterns do not compile: {error}"
            ))
        })?;
        let rules = Self {
            profile,
            registry,
            schema,
        };
        rules.prefix()?;
        Ok(rules)
    }

    /// The schema tag these rules record under.
    #[must_use]
    pub fn schema(&self) -> &str {
        &self.schema
    }

    /// The profile these rules classify with.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// The prefix a criterion identifier carries.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] when the profile maps no prefix to [`CRITERION_ROLE`].
    pub fn prefix(&self) -> Result<&str, Error> {
        self.profile
            .prefix_for(CRITERION_ROLE)
            .ok_or_else(|| Error::UndeclaredRole(CRITERION_ROLE.to_owned()))
    }

    /// Check that a token is a bare criterion identifier under this deployment's profile.
    ///
    /// The token is the identifier *without* a version marker: the `criterion` role's pattern covers
    /// `<prefix><slug>`, and the marker is what a [`Reference`] adds on top of it.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`], or [`Error::InvalidCriterion`] naming the naming layer's own code
    /// when it refuses the token.
    pub fn check(&self, id: &str) -> Result<(), Error> {
        self.prefix()?;
        if id.is_empty() || id.trim() != id {
            return Err(Error::InvalidCriterion(format!(
                "{id:?} is not a criterion identifier: an identifier is a non-empty token with no \
                 surrounding whitespace"
            )));
        }
        match self.registry.classify(id) {
            NamingVerdict::Ok {
                role: Some(carried),
                ..
            } if carried == CRITERION_ROLE => Ok(()),
            NamingVerdict::Ok { role: carried, .. } => Err(Error::InvalidCriterion(format!(
                "{id:?} carries role {:?}, not {CRITERION_ROLE:?}",
                carried.unwrap_or_else(|| "unknown".to_owned())
            ))),
            NamingVerdict::Info { code, detail } | NamingVerdict::Denied { code, detail } => {
                Err(Error::InvalidCriterion(format!("{code}: {detail}")))
            }
        }
    }

    /// Read a versioned reference: the identifier, then the marker it carries.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidCriterion`] for a token with no marker, a malformed marker, or an identifier
    /// the profile refuses, and [`Error::UndeclaredRole`] for a profile without the role.
    pub fn reference(&self, token: &str) -> Result<Reference, Error> {
        let reference = Reference::parse(token)?;
        self.check(&reference.id)?;
        Ok(reference)
    }

    /// Mint the identifier for a slug at a version.
    ///
    /// The slug is normalised - lowercased, punctuation folded to `-`, runs collapsed, leading and
    /// trailing separators trimmed - and then the *profile* decides whether the result is an
    /// identifier, exactly as [`Rules::check`] would for an identifier somebody else minted.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`], or [`Error::InvalidCriterion`] when the slug normalises to nothing
    /// or to something the profile's own pattern refuses.
    pub fn mint(&self, slug: &str, version: Version) -> Result<Reference, Error> {
        let prefix = self.prefix()?;
        let normalised = normalise_slug(slug);
        if normalised.is_empty() {
            return Err(Error::InvalidCriterion(format!(
                "the slug {slug:?} normalises to nothing; expected at least one ASCII letter or \
                 digit"
            )));
        }
        let id = format!("{prefix}{normalised}");
        self.check(&id)?;
        Ok(Reference::new(id, version))
    }
}

/// Why a criterion, an evaluation or a receipt was refused.
///
/// Every variant carries a stable [`code`](Self::code): a refusal is consumed by a caller that has to
/// route it, and a code that moves between releases is a routing table that silently stops working. A
/// new refusal gets a new code; none is renamed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A required field was absent, empty or whitespace.
    MissingField(&'static str),
    /// A document does not conform to the shape this crate reads.
    SchemaViolation(String),
    /// A token is not a version-bearing criterion reference.
    InvalidCriterion(String),
    /// The `version` a document declared disagrees with the marker its identifier carries.
    VersionConflict {
        /// The criterion id, without its marker.
        id: String,
        /// The version the identifier's marker names.
        marker: Version,
        /// The version the `version` field declared.
        declared: u32,
    },
    /// A criterion declares no checks.
    NoChecks(String),
    /// One criterion names two checks the same.
    DuplicateCheck {
        /// The criterion id, without its marker.
        criterion: String,
        /// The check name both of them carry.
        check: String,
    },
    /// A value cannot be canonicalised, so nothing carrying it can be cited by digest.
    MalformedValue(String),
    /// A check reads an attribute the readings do not carry.
    MissingObservation {
        /// The check, named for the attribute it reads.
        check: String,
    },
    /// An expectation is not one this crate implements.
    UnknownExpectation(String),
    /// A failure action is not one this crate implements.
    UnknownFailureAction(String),
    /// The library holds no criterion at that exact version.
    UnknownCriterion(String),
    /// The library already holds other bytes under this id and version.
    RevisionConflict {
        /// The versioned reference that was offered.
        reference: String,
        /// The digest of the revision already held.
        held: String,
        /// The digest of the revision offered.
        offered: String,
    },
    /// An instant is not RFC 3339, or names an instant that does not exist.
    InvalidTimestamp {
        /// The field that carried it.
        field: &'static str,
        /// The text that was refused.
        text: String,
        /// The first thing wrong with it.
        problem: &'static str,
    },
    /// A role a document cites is not declared by the naming profile.
    UndeclaredRole(String),
}

impl Error {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MissingField(_) => "missing_field",
            Self::SchemaViolation(_) => "schema_violation",
            Self::InvalidCriterion(_) => "invalid_criterion",
            Self::VersionConflict { .. } => "version_conflict",
            Self::NoChecks(_) => "no_checks",
            Self::DuplicateCheck { .. } => "duplicate_check",
            Self::MalformedValue(_) => "malformed_value",
            Self::MissingObservation { .. } => "missing_observation",
            Self::UnknownExpectation(_) => "unknown_expectation",
            Self::UnknownFailureAction(_) => "unknown_failure_action",
            Self::UnknownCriterion(_) => "unknown_criterion",
            Self::RevisionConflict { .. } => "revision_conflict",
            Self::InvalidTimestamp { .. } => "invalid_timestamp",
            Self::UndeclaredRole(_) => "undeclared_role",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingField(name) => write!(f, "required field {name} is missing or empty"),
            Self::SchemaViolation(detail) => {
                write!(f, "the document violates the contract: {detail}")
            }
            Self::InvalidCriterion(detail) => f.write_str(detail),
            Self::VersionConflict {
                id,
                marker,
                declared,
            } => write!(
                f,
                "{id} declares version {declared} but its identifier carries @{marker}; a criterion \
                 whose two versions disagree judges against whichever one a reader happens to \
                 believe"
            ),
            Self::NoChecks(id) => write!(
                f,
                "{id} declares no checks; a criterion that checks nothing is satisfied by everything"
            ),
            Self::DuplicateCheck { criterion, check } => write!(
                f,
                "{criterion} names the check {check:?} twice; two outcomes under one label make the \
                 evaluation ambiguous about which one applied"
            ),
            Self::MalformedValue(detail) => write!(
                f,
                "the document cannot be canonicalised, so it cannot be cited by digest: {detail}"
            ),
            Self::MissingObservation { check } => write!(
                f,
                "the check {check:?} reads an attribute the readings do not carry; a value check \
                 cannot be answered by silence"
            ),
            Self::UnknownExpectation(detail) => {
                write!(f, "unknown expectation: {detail}")
            }
            Self::UnknownFailureAction(detail) => write!(
                f,
                "unknown failure action {detail:?}; expected deny, escalate or flag"
            ),
            Self::UnknownCriterion(reference) => write!(
                f,
                "the library holds no criterion {reference}; judging resolves the version the \
                 reference names, never the latest one that happens to be there"
            ),
            Self::RevisionConflict {
                reference,
                held,
                offered,
            } => write!(
                f,
                "{reference} already has a revision with digest {held}, and this one has {offered}; \
                 a version that means two things makes every receipt that cites it unreadable"
            ),
            Self::InvalidTimestamp {
                field,
                text,
                problem,
            } => write!(f, "{field} {text:?} is not an RFC 3339 instant: {problem}"),
            Self::UndeclaredRole(role) => write!(
                f,
                "the naming profile does not declare role {role:?}, so a reference carrying it \
                 cannot be classified and is refused rather than passed through unchecked"
            ),
        }
    }
}

impl std::error::Error for Error {}

/// Whether a string is a schema tag: a dotted lowercase name, then `/v` and digits.
fn is_schema_tag(text: &str) -> bool {
    let Some((name, version)) = text.rsplit_once('/') else {
        return false;
    };
    if name.is_empty()
        || name.len() > 96
        || !name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
        })
    {
        return false;
    }
    let Some(digits) = version.strip_prefix('v') else {
        return false;
    };
    !digits.is_empty() && digits.len() <= 9 && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// Fold a human string into the slug grammar a profile pattern is likely to accept.
///
/// This widens what a caller may type; it does not decide whether the result is an identifier. The
/// profile's pattern is asked next, and it is the only authority.
fn normalise_slug(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut separated = false;
    for character in text.chars() {
        let kept = if character.is_ascii_alphanumeric() {
            Some(character.to_ascii_lowercase())
        } else if matches!(character, '-' | '_') {
            Some(character)
        } else {
            None
        };
        match kept {
            Some('-') => {
                if !separated && !out.is_empty() {
                    out.push('-');
                    separated = true;
                }
            }
            Some(character) => {
                out.push(character);
                separated = false;
            }
            None => {
                if !separated && !out.is_empty() {
                    out.push('-');
                    separated = true;
                }
            }
        }
    }
    while out.ends_with('-') || out.ends_with('_') {
        out.pop();
    }
    out.trim_start_matches(|character: char| !character.is_ascii_alphanumeric())
        .to_owned()
}

/// Refuse an empty required string, naming the field.
fn require(field: &'static str, value: &str) -> Result<(), Error> {
    if value.trim().is_empty() {
        Err(Error::MissingField(field))
    } else {
        Ok(())
    }
}
