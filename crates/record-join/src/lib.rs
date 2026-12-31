//! Three record dialects, one view per subject, and an explicit hole where a section is missing.
//!
//! A subject is described by several systems that never agreed on a shape. The placement dialect
//! says a subject is `seated` in a `zone` on a `node`; the readiness dialect says it is `ready` or
//! `not-ready`, checked at an instant, against names it writes as one comma-separated field; the
//! purpose dialect calls the reason a subject exists an `intent`. Each of them names the subject by
//! the same identifier, and almost nothing else agrees.
//!
//! This crate joins them by that identifier and normalises the three vocabularies into one
//! [`SubjectView`]. It is read-only: it reads the sources a caller passes in, writes nothing, and
//! owns no clock - the instant a view is taken for arrives as the `as_of` parameter of
//! [`Projection::read`].
//!
//! # The hole is the point
//!
//! A join that fills a missing section with a default produces a view that cannot be told apart
//! from a complete one, and the default is always a lie. A subject with no readiness record is not
//! a subject that is not ready: one is a statement about the records, the other a statement about
//! the subject, and a caller that cannot tell them apart will act on the wrong one.
//!
//! So a section is a [`Section`]: [`Section::Resolved`] carries the normalised record,
//! [`Section::Unresolved`] carries a [`Reason`] for why there is no usable one, and there is no
//! variant that stands in for both. There is no `Default` for a section, and no `bool` anywhere in
//! this crate's vocabulary for "we do not know".
//!
//! The reasons are coded, and each is a different fact:
//!
//! | [`Reason::code`] | meaning |
//! |---|---|
//! | `absent` | no record in that dialect names this subject |
//! | `ambiguous` | more than one record does, and the projection will not choose between them |
//! | `unreadable` | a record names this subject and could not be normalised; the refusal is kept |
//!
//! # Nothing disappears
//!
//! A record whose subject identifier the naming profile refuses is not silently dropped: it is
//! listed in [`Projection::unattributed`] with the refusal that stopped it. A record with a
//! readable subject but an unusable body makes its section [`Reason::Unreadable`] rather than
//! vanishing. A record with an identifier from another dialect is refused by the profile's role
//! check rather than joined into the wrong section.
//!
//! # Identifiers come from the naming profile
//!
//! Nothing in this crate spells an identifier. [`Rules`] holds a [`naming_profile::Profile`] and
//! the registry derived from it, and every identifier is classified through it: the subject
//! identifiers carry the profile's `subject` role, and each record identifier carries the role of
//! its own dialect (`subject.placement`, `subject.readiness`, `subject.purpose`). A deployment that
//! is not the one this was extracted from supplies its own profile - [`Rules::for_estate`] names an
//! estate root - and gets its own vocabulary. A role the profile does not declare is
//! [`Error::UndeclaredRole`], not an unchecked field.
//!
//! # Determinism
//!
//! The same records supplied in any insertion order produce an equal projection and a byte-identical
//! [`Projection::render`]. That is not an accident of the implementation: every collection that
//! reaches the output is sorted by a total order that does not depend on arrival (subjects by
//! identifier, a dialect's records by their whole value, criterion lists by their members), and the
//! projection never reads a clock to break a tie.
//!
//! # No ambient authority
//!
//! No environment, no socket, no filesystem, no clock. Records arrive through the traits in
//! [`source`], a deployment implements them over whatever it stores, and [`source::MemoryRecords`]
//! exists so a test can run without one. The projection reads those traits and nothing else, which
//! is what lets the same tests run under qemu on arm64 with no network.
//!
//! # What this crate does not do
//!
//! It does not convert an instant into a number, so it never orders two instants: a civil-calendar
//! conversion and a leap-second policy are the deployment's to choose. It checks that a timestamp is
//! shaped like RFC 3339 and carries it as text. It does not merge two records for one section into
//! one - that is [`Reason::Ambiguous`] - and it does not promote a section's absence into a value.
//!
//! # Example
//!
//! ```rust
//! use record_join::{MemoryRecords, PlacementRecord, Projection, ReadinessRecord, Rules};
//!
//! const ADA: &str = "urn:diverge:chat:person:ada";
//!
//! let rules = Rules::for_estate("diverge").expect("the default profile for this root");
//! let mut records = MemoryRecords::new();
//! records
//!     .insert_placement(PlacementRecord::new(
//!         "diverge:subject.placement:ada-1",
//!         ADA,
//!         "workshop",
//!         "seated",
//!         "2026-12-30T09:00:00Z",
//!     ))
//!     .expect("a placement record under the profile's role");
//! records
//!     .insert_readiness(ReadinessRecord::new(
//!         "diverge:subject.readiness:ada-1",
//!         ADA,
//!         "ready",
//!         "2026-12-30T10:00:00Z",
//!         "hygiene, lighting",
//!     ))
//!     .expect("a readiness record under the profile's role");
//!
//! let projection = Projection::read(&records, &rules, "2026-12-30T12:00:00Z").expect("a projection");
//! let view = projection.view(ADA).expect("the subject is joined");
//!
//! assert!(view.placement.is_resolved());
//! assert_eq!(
//!     view.readiness_state(),
//!     Some(record_join::ReadinessState::Ready)
//! );
//! // No purpose record names this subject, and a hole is not a default.
//! assert!(view.purpose.value().is_none());
//! assert_eq!(view.purpose.reason().expect("a reason").code(), "absent");
//! assert_eq!(view.unresolved_count(), 1);
//! assert!(!view.is_complete());
//! assert!(projection.unattributed().is_empty());
//! ```

#![deny(missing_docs)]

use std::fmt;

use naming_profile::{Profile, Registry, Verdict};

mod time;

pub mod dialect;
pub mod join;
pub mod source;

pub use dialect::{PlacementRecord, PurposeRecord, ReadinessRecord};
pub use join::{Projection, SubjectView, Unattributed};
pub use source::{
    MemoryRecords, PlacementSource, PurposeSource, ReadinessSource, RecordSources, SourceError,
};

/// The role a placement record's identifier carries.
pub const PLACEMENT_ROLE: &str = "subject.placement";

/// The role a readiness record's identifier carries.
pub const READINESS_ROLE: &str = "subject.readiness";

/// The role a purpose record's identifier carries.
pub const PURPOSE_ROLE: &str = "subject.purpose";

/// The role the subject identifiers themselves carry, re-exported so a caller does not have to
/// remember that it comes from the naming layer.
pub const SUBJECT_ROLE: &str = naming_profile::SUBJECT_ROLE;

/// The tag the rendered view carries, so a reader of a diff knows which shape it was rendered in.
pub const VIEW_SCHEMA: &str = "record-join.view/v1";

/// One of the three record dialects the projection joins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Dialect {
    /// Where the subject sits: `subject.placement`.
    Placement,
    /// Whether the subject may proceed: `subject.readiness`.
    Readiness,
    /// Why the subject exists: `subject.purpose`.
    Purpose,
}

impl Dialect {
    /// Every dialect, in the order a view lists them.
    pub const ALL: [Self; 3] = [Self::Placement, Self::Readiness, Self::Purpose];

    /// The role this dialect's record identifiers carry.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Placement => PLACEMENT_ROLE,
            Self::Readiness => READINESS_ROLE,
            Self::Purpose => PURPOSE_ROLE,
        }
    }
}

impl fmt::Display for Dialect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where a subject sits, in the projection's own vocabulary.
///
/// The placement dialect calls the site a `zone` and the host a `node`; those words stop at
/// [`dialect::PlacementRecord`]. A caller reading a view never has to know which dialect a field
/// came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    /// The dialect record this was normalised from.
    pub record: String,
    /// The site the subject sits at.
    pub site: String,
    /// The host it sits on, when the record names one.
    pub host: Option<String>,
    /// Whether the subject is seated there.
    pub state: PlacementState,
    /// When the placement was recorded, as RFC 3339 text.
    pub recorded_at: String,
}

/// Whether a subject is seated at a placement.
///
/// The dialect's words are `seated` and `vacated`; the projection's are `active` and `vacated`.
/// Normalising one word onto the other is the whole of what a dialect layer is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlacementState {
    /// Seated at the site.
    Active,
    /// Given up, or never occupied.
    Vacated,
}

impl PlacementState {
    /// Every state.
    pub const ALL: [Self; 2] = [Self::Active, Self::Vacated];

    /// The wire spelling in the projection's vocabulary.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Vacated => "vacated",
        }
    }

    /// Read the dialect's word for a state, refusing anything outside its vocabulary.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownWord`], naming the dialect and the field.
    pub fn parse(word: &str) -> Result<Self, Error> {
        match word {
            "seated" => Ok(Self::Active),
            "vacated" => Ok(Self::Vacated),
            other => Err(Error::UnknownWord {
                dialect: Dialect::Placement,
                field: "placement.state",
                word: other.to_owned(),
            }),
        }
    }
}

impl fmt::Display for PlacementState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether a subject may proceed, in the projection's own vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReadinessState {
    /// Recorded as ready.
    Ready,
    /// Recorded as not ready. This is a statement about the subject.
    NotReady,
    /// Recorded as waiting on something; neither ready nor refused.
    Pending,
}

impl ReadinessState {
    /// Every state.
    pub const ALL: [Self; 3] = [Self::Ready, Self::NotReady, Self::Pending];

    /// The wire spelling in the projection's vocabulary.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::NotReady => "not-ready",
            Self::Pending => "pending",
        }
    }

    /// Read the dialect's word for a readiness state, refusing anything outside its vocabulary.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownWord`], naming the dialect and the field.
    pub fn parse(word: &str) -> Result<Self, Error> {
        match word {
            "ready" => Ok(Self::Ready),
            "not-ready" => Ok(Self::NotReady),
            "pending" => Ok(Self::Pending),
            other => Err(Error::UnknownWord {
                dialect: Dialect::Readiness,
                field: "readiness.state",
                word: other.to_owned(),
            }),
        }
    }
}

impl fmt::Display for ReadinessState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A readiness record normalised: a state, the instant it was checked, and what it was checked
/// against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readiness {
    /// The dialect record this was normalised from.
    pub record: String,
    /// The recorded state.
    pub state: ReadinessState,
    /// When the state was checked, as RFC 3339 text.
    pub checked_at: String,
    /// The criteria it was checked against, sorted and unique.
    ///
    /// The dialect writes these as one comma-separated field. Order in that string is not
    /// information and is not preserved; a repeated member is refused rather than folded away.
    pub criteria: Vec<String>,
}

/// Why a subject exists, normalised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Purpose {
    /// The dialect record this was normalised from.
    pub record: String,
    /// The declared reason. The dialect calls it an `intent`.
    pub statement: String,
    /// Who declared it, when the record names somebody. Opaque to this crate.
    pub declared_by: Option<String>,
    /// When it was declared, as RFC 3339 text.
    pub declared_at: String,
}

/// Why a section has no value.
///
/// Each variant is a different fact and a caller is expected to route on [`Reason::code`]. The one
/// thing none of them means is "no": an absent readiness record says nothing about whether the
/// subject is ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// No record in that dialect names this subject.
    Absent,
    /// More than one record in that dialect names this subject.
    ///
    /// The projection does not choose. Choosing would make the answer depend on which record
    /// arrived first, and a view whose content depends on write order is a view two readers can
    /// disagree about. The record identifiers are listed, sorted, so a reader can resolve it.
    Ambiguous {
        /// The competing record identifiers, sorted.
        records: Vec<String>,
    },
    /// A record names this subject and could not be normalised.
    Unreadable {
        /// The record's identifier, as the dialect wrote it.
        record: String,
        /// The refusal, kept whole so the reason a section is empty is checkable.
        refusal: Error,
    },
}

impl Reason {
    /// A stable code for this reason.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::Ambiguous { .. } => "ambiguous",
            Self::Unreadable { .. } => "unreadable",
        }
    }

    /// The record identifiers this reason names, in the order it lists them.
    ///
    /// Empty for [`Reason::Absent`]: there is no record to name.
    #[must_use]
    pub fn records(&self) -> Vec<&str> {
        match self {
            Self::Absent => Vec::new(),
            Self::Ambiguous { records } => records.iter().map(String::as_str).collect(),
            Self::Unreadable { record, .. } => vec![record.as_str()],
        }
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Absent => f.write_str("absent: no record of this dialect names the subject"),
            Self::Ambiguous { records } => write!(
                f,
                "ambiguous: {} records name the subject ({})",
                records.len(),
                records.join(", ")
            ),
            Self::Unreadable { record, refusal } => {
                write!(f, "unreadable: {record} was refused ({})", refusal.code())
            }
        }
    }
}

/// A section that has no value, and the fact that it has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unresolved {
    /// The dialect the section belongs to.
    pub dialect: Dialect,
    /// Why it has no value.
    pub reason: Reason,
}

impl Unresolved {
    /// The reason's stable code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.reason.code()
    }
}

impl fmt::Display for Unresolved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} is unresolved: {}", self.dialect, self.reason)
    }
}

/// One section of a subject's view: the thing, or an explicit statement that there is no thing.
///
/// The two are different variants on purpose. A `false`, an empty string or a `Default` cannot
/// stand in for "nobody recorded anything", because the caller could not tell it from a recorded
/// negative. Construct one with [`Section::Resolved`] or through [`Projection::read`], never with a
/// fallback value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Section<T> {
    /// A record was supplied for this section and normalised.
    Resolved(T),
    /// No usable record was supplied, and the view says why.
    Unresolved(Unresolved),
}

impl<T> Section<T> {
    /// The value, when there is one.
    ///
    /// `None` means **no record**, not "no". A readiness section that answers `None` says nothing
    /// about whether the subject is ready.
    #[must_use]
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Resolved(value) => Some(value),
            Self::Unresolved(_) => None,
        }
    }

    /// Whether a record normalised into this section.
    #[must_use]
    pub fn is_resolved(&self) -> bool {
        matches!(self, Self::Resolved(_))
    }

    /// Why this section is empty, when it is.
    #[must_use]
    pub fn unresolved(&self) -> Option<&Unresolved> {
        match self {
            Self::Resolved(_) => None,
            Self::Unresolved(unresolved) => Some(unresolved),
        }
    }

    /// The reason this section is empty, when it is.
    #[must_use]
    pub fn reason(&self) -> Option<&Reason> {
        self.unresolved().map(|unresolved| &unresolved.reason)
    }
}

/// The vocabulary a projection classifies with, and the only authority on what an identifier is.
///
/// A `Rules` owns a [`Profile`] and the [`Registry`] derived from it, so a token is classified by
/// the naming layer rather than by a pattern written here. It is not `Clone`: a registry is a set of
/// compiled patterns, and a caller who needs a second one builds it from the same profile.
#[derive(Debug)]
pub struct Rules {
    profile: Profile,
    registry: Registry,
}

impl Rules {
    /// Rules for a deployment, from its profile.
    ///
    /// The four roles this crate needs - the three dialects and `subject` - are required up front,
    /// because a record or a subject carrying a role the profile does not declare cannot be
    /// classified, and a reference this crate cannot classify is one it cannot refuse.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] when the profile does not map one of the four roles to a prefix, or
    /// [`Error::Malformed`] when the profile's own patterns do not compile.
    pub fn new(profile: Profile) -> Result<Self, Error> {
        let registry = profile
            .to_role_registry()
            .map_err(|error| Error::Malformed {
                field: "profile",
                detail: format!("the naming profile's patterns do not compile: {error}"),
            })?;
        let rules = Self { profile, registry };
        for role in [PLACEMENT_ROLE, READINESS_ROLE, PURPOSE_ROLE, SUBJECT_ROLE] {
            rules.prefix(role)?;
        }
        Ok(rules)
    }

    /// Rules for a deployment that keeps the default shape and names its own estate root.
    ///
    /// `Rules::for_estate("acme")` classifies subjects under `urn:acme:...` and records under
    /// `diverge:<role>:...`. The estate name is a root, not an alias: a record minted under another
    /// estate is refused, and that is the point - an identifier should say whose estate it belongs
    /// to.
    ///
    /// # Errors
    ///
    /// Whatever [`naming_profile::Profile::default_profile_for_estate`] refuses for the name, and
    /// then whatever [`Rules::new`] refuses.
    pub fn for_estate(estate: &str) -> Result<Self, Error> {
        let profile =
            Profile::default_profile_for_estate(estate).map_err(|error| Error::Malformed {
                field: "estate",
                detail: error.to_string(),
            })?;
        Self::new(profile)
    }

    /// The default profile: `urn:diverge:<platform>:<kind>:<id>` subjects.
    ///
    /// # Errors
    ///
    /// As [`Rules::new`].
    pub fn default_profile() -> Result<Self, Error> {
        Self::new(Profile::default_profile())
    }

    /// The profile these rules classify with.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// The prefix a role's identifiers carry.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] when the profile does not map the role to a prefix: an unclassified
    /// reference is refused rather than accepted unchecked.
    pub fn prefix(&self, role: &str) -> Result<&str, Error> {
        self.profile
            .prefix_for(role)
            .ok_or_else(|| Error::UndeclaredRole(role.to_owned()))
    }

    /// Check that a token is an identifier of a role, classified by the profile.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] when the profile does not declare the role, or
    /// [`Error::InvalidIdentifier`] naming the naming layer's own code when it refuses the token.
    pub fn check(&self, role: &str, token: &str) -> Result<(), Error> {
        self.prefix(role)?;
        if token.is_empty() || token.trim() != token {
            return Err(Error::InvalidIdentifier {
                role: role.to_owned(),
                token: token.to_owned(),
                detail: "an identifier is a non-empty token with no surrounding whitespace"
                    .to_owned(),
            });
        }
        match self.registry.classify(token) {
            Verdict::Ok {
                role: Some(carried),
                ..
            } if carried == role => Ok(()),
            Verdict::Ok { role: carried, .. } => Err(Error::InvalidIdentifier {
                role: role.to_owned(),
                token: token.to_owned(),
                detail: format!(
                    "it carries role {:?}, not {role:?}",
                    carried.unwrap_or_else(|| "unknown".to_owned())
                ),
            }),
            Verdict::Info { code, detail } | Verdict::Denied { code, detail } => {
                Err(Error::InvalidIdentifier {
                    role: role.to_owned(),
                    token: token.to_owned(),
                    detail: format!("{code}: {detail}"),
                })
            }
        }
    }

    /// Check that a token is a subject identifier under this deployment's estate root.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] or [`Error::InvalidIdentifier`].
    pub fn subject(&self, token: &str) -> Result<(), Error> {
        self.check(SUBJECT_ROLE, token)
    }
}

/// Why a record, a reference or a read was refused.
///
/// Every variant carries a stable [`code`](Self::code): a refusal is consumed by a caller that has
/// to route it, and a code that moves between releases is a routing table that silently stops
/// working. A new refusal gets a new code; none is renamed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A required field was absent, empty or whitespace.
    MissingField(&'static str),
    /// A token is not an identifier of the role it was used as.
    InvalidIdentifier {
        /// The role the token was used as.
        role: String,
        /// The token.
        token: String,
        /// What the naming layer said, or what was wrong with the token's shape.
        detail: String,
    },
    /// A role the profile does not declare.
    UndeclaredRole(String),
    /// A dialect's word is outside the vocabulary this crate maps.
    UnknownWord {
        /// The dialect that used the word.
        dialect: Dialect,
        /// The field that carried it.
        field: &'static str,
        /// The word.
        word: String,
    },
    /// A timestamp is not RFC 3339, or names an instant that does not exist.
    InvalidTimestamp {
        /// The field that carried it.
        field: &'static str,
        /// The text that was refused.
        text: String,
        /// The first thing wrong with it.
        problem: &'static str,
    },
    /// A field is shaped in a way the dialect's own contract does not allow.
    Malformed {
        /// The field that carried it.
        field: &'static str,
        /// What was wrong with it.
        detail: String,
    },
    /// A source already holds a record under this identifier.
    DuplicateRecord(String),
    /// A source could not be read.
    Source(SourceError),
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
            Self::InvalidIdentifier { .. } => "invalid_identifier",
            Self::UndeclaredRole(_) => "undeclared_role",
            Self::UnknownWord { .. } => "unknown_word",
            Self::InvalidTimestamp { .. } => "invalid_timestamp",
            Self::Malformed { .. } => "malformed",
            Self::DuplicateRecord(_) => "duplicate_record",
            Self::Source(_) => "source_failure",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingField(name) => write!(f, "required field {name} is missing or empty"),
            Self::InvalidIdentifier {
                role,
                token,
                detail,
            } => write!(f, "{token:?} is not a {role} identifier: {detail}"),
            Self::UndeclaredRole(role) => write!(
                f,
                "the naming profile does not declare role {role:?}, so a reference carrying it \
                 cannot be classified and is refused rather than passed through unchecked"
            ),
            Self::UnknownWord {
                dialect,
                field,
                word,
            } => write!(
                f,
                "{field} carries {word:?}, which is not a word the {dialect} dialect declares"
            ),
            Self::InvalidTimestamp {
                field,
                text,
                problem,
            } => write!(f, "{field} {text:?} is not an RFC 3339 instant: {problem}"),
            Self::Malformed { field, detail } => write!(f, "{field} is malformed: {detail}"),
            Self::DuplicateRecord(id) => {
                write!(f, "the source already holds a record under {id}")
            }
            Self::Source(error) => write!(f, "a record source could not be read: {error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<SourceError> for Error {
    fn from(error: SourceError) -> Self {
        Self::Source(error)
    }
}

/// Whether a string is a printable ASCII token: no spaces, no control characters.
pub(crate) fn is_ascii_token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
}

/// Refuse an empty or padded required string, returning it when it is fine.
pub(crate) fn require(field: &'static str, value: &str) -> Result<String, Error> {
    if value.trim().is_empty() {
        return Err(Error::MissingField(field));
    }
    if value.trim() != value {
        return Err(Error::Malformed {
            field,
            detail: format!("{value:?} carries leading or trailing whitespace"),
        });
    }
    Ok(value.to_owned())
}

/// Render free text so one fact stays on one line and the rendering stays ASCII.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ' '..='~' => out.push(character),
            other => out.push_str(&format!("\\u{{{:x}}}", other as u32)),
        }
    }
    out
}
