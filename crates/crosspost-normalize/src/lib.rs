//! One submission in, one payload per target out, and a refusal that stays where it started.
//!
//! A post is written once and published in several places, and no two places accept the same
//! thing. One has a character limit, one insists on a title, one is a read-only mirror that must
//! never be written to, and one needs the post addressed to a destination before it will take it.
//!
//! This crate turns **one** [`Submission`] into a [`Payload`] per target. What each target accepts
//! is a [`Table`] of [`Capability`] entries that an operator supplies as data. Nothing here names a
//! platform, a vendor or an organ: a target is a subject identifier, and the vocabulary that
//! classifies it arrives as a [`naming_profile::Profile`] held by a [`Normalizer`]. A deployment
//! that is not the one this was written against supplies its own profile (or names its own estate
//! root with [`Normalizer::for_estate`]) and gets its own target vocabulary with no code change.
//!
//! # The capability table is data, and it says five things per target
//!
//! | field | meaning |
//! |---|---|
//! | `target` | the target, as a subject identifier the profile classifies |
//! | `max_body_chars` | a limit in characters, or `None` for no limit |
//! | `required` | the optional parts of the post this target insists on |
//! | `required_destinations` | destinations the post must be addressed to, as tag names |
//! | `overflow` | what happens when the body is over the limit: refuse, or truncate |
//! | `read_only` | a target that is refused outright, without looking at the body at all |
//!
//! A [`Capability`] built with [`Capability::new`] has no limit, no requirements, no destinations,
//! [`Overflow::Refuse`] and is not read-only: absent a declared rule, a body that does not fit is
//! refused, because a target that silently dropped words is worse than a target that said no.
//!
//! A destination is the name of a tag the post carries. A target that requires one requires the
//! post to be addressed, and the addressing a post carries is its tags, so a required destination
//! is satisfied by a tag of that name and by nothing else. This keeps the crate's input to a
//! submission and a table; there is no second mapping for a caller to keep in step.
//!
//! # Partial failure is first class
//!
//! A target that cannot be made valid fails **alone**, as a [`Refusal`] with a stable
//! [`code`](Refusal::code), while every other target in the table still receives a payload:
//!
//! | [`Refusal::code`] | meaning |
//! |---|---|
//! | `read_only` | the table marks this target as one that must not be written to |
//! | `missing_field` | a part of the post the target requires is absent or blank |
//! | `missing_destination` | the post does not carry a tag naming a required destination |
//! | `body_too_long` | the body is over the limit and the target refuses over-long bodies |
//!
//! No target's outcome is inferred from another's. [`Dispatch::plans`] has one [`TargetPlan`] for
//! every entry in the table, in target order, and each one is either a payload or a refusal: the
//! caller reads the set rather than folding it, and nothing about one target is computed from
//! another. A refusal carries its own target, so a log line made from it alone still says where it
//! happened.
//!
//! The refusal reasons are checked in one fixed order and the first failure is reported:
//! `read_only` first, because a read-only target is refused outright and its body is not examined
//! at all; then `required`, in the order the capability lists those requirements; then
//! `required_destinations`, in the order the capability lists them; then the body limit. The order
//! is documented because it is what makes a refusal reproducible, not because one reason is worse
//! than another.
//!
//! # The truncation rule, stated in full
//!
//! [`Overflow::Truncate`] carries a marker. When the body is longer than the limit:
//!
//! 1. the budget is the limit minus the marker's own length in characters;
//! 2. the first `budget` characters of the body are taken as the head;
//! 3. the head is cut at its **last** space, and trailing whitespace is trimmed from the cut; when
//!    there is no space in the head, the whole head stands; when the trimmed cut is empty (a head
//!    made only of spaces), the untrimmed head stands, so a body is never blanked;
//! 4. the marker is appended.
//!
//! The result is never longer than the limit and never empty, and a body that already fits is
//! carried byte for byte: nothing is trimmed, re-wrapped or normalised on the way through. A
//! capability whose marker is at least as long as its limit is refused as a malformed table,
//! because it is a rule that could never be satisfied.
//!
//! A character is a Unicode scalar value. A limit in bytes or in grapheme clusters is a different
//! policy and would need a different field; the table states characters, so the count is
//! `chars().count()` and nothing here guesses at what a reader would call a letter.
//!
//! # Determinism
//!
//! The same submission and the same capability table produce byte-identical payloads and the same
//! per-target outcomes whatever order the table listed its targets in. That is a property of the
//! construction, not of luck: a [`Table`] is a map keyed by target, so [`Table::plan`] walks
//! targets in identifier order, and [`Payload::render`] and [`Dispatch::render`] write a fixed
//! field order with a fixed escape. A table with a defect is refused as a whole, and the defect
//! reported does not depend on the order the entries arrived in either: entries are ordered by
//! target before any of them is checked.
//!
//! # No ambient authority
//!
//! No clock, no environment, no socket, no filesystem. A capability table arrives through
//! [`source::CapabilitySource`], an operator implements it over whatever it configures, and
//! [`source::MemoryCapabilities`] exists so a test can run without one. Nothing in this crate
//! mints a timestamp, so an attempt instant is the caller's to supply when it actually attempts
//! delivery.
//!
//! # What this crate does not do
//!
//! It does not deliver anything, and a [`Payload`] is not a receipt. The submission's own target
//! results are not consulted: a payload is what a target is asked to accept, a
//! [`post_model::TargetResult`] is what a target answered, and normalising happens before
//! delivery. For that reason nothing here mints a `TargetResult::succeeded` - the caller attempts
//! each delivery and records what came back, which is the only place a success can come from.
//! It also does not merge two capabilities for one target: two entries for one target are a
//! routing conflict and the table is refused.
//!
//! # Example
//!
//! ```rust
//! use crosspost_normalize::{Capability, Normalizer, Requirement};
//! use naming_profile::Profile;
//! use post_model::{Contract, Post, PostKind, Rules, Submission, Tag};
//!
//! let rules = Rules::new(
//!     Profile::default_profile_for_estate("example").expect("an estate name"),
//!     Contract::default(),
//! )
//! .expect("the default profile declares subject");
//! let post = Post::new(
//!     &rules,
//!     "forum.example",
//!     "abc123",
//!     PostKind::Announcement,
//!     "A body that fits everywhere it is offered.",
//!     "2026-12-30T10:00:00Z",
//! )
//! .expect("a well-formed post")
//! .with_title("A title")
//! .with_tag(Tag::new("news").in_vocabulary("topic"));
//! let submission =
//!     Submission::new(&rules, post, Vec::new()).expect("a submission with no outcomes yet");
//!
//! let normalizer = Normalizer::for_estate("example").expect("the default profile declares subject");
//! let table = normalizer
//!     .table(vec![
//!         Capability::new("urn:example:chat.example:channel:news")
//!             .limited_to(200)
//!             .requiring(Requirement::Title),
//!         Capability::new("urn:example:mirror.example:channel:archive").read_only(),
//!     ])
//!     .expect("a table with one rule per target");
//!
//! let dispatch = table.plan(&submission).expect("a plan for every target");
//! assert_eq!(dispatch.len(), 2);
//! assert_eq!(dispatch.ready_count(), 1);
//! assert_eq!(dispatch.refused_count(), 1);
//!
//! // One target failing is that target's row, and no other target's.
//! let mirror = dispatch
//!     .plan("urn:example:mirror.example:channel:archive")
//!     .expect("the table named this target");
//! assert_eq!(mirror.refusal().expect("a refusal").code(), "read_only");
//! assert!(dispatch
//!     .plan("urn:example:chat.example:channel:news")
//!     .expect("the table named this target")
//!     .is_ready());
//! ```

#![deny(missing_docs)]

use std::collections::BTreeMap;
use std::fmt;

use naming_profile::{Profile, Registry, Verdict};
use post_model::Submission;

pub mod source;

mod plan;
mod table;

pub use plan::{Dispatch, Outcome, Payload, Refusal, TargetPlan};
pub use source::{CapabilitySource, MemoryCapabilities, SourceError};
pub use table::{Capability, Overflow, Requirement, Table};

/// The tag a rendered payload carries, so a reader of a diff knows which shape it was rendered in.
pub const PAYLOAD_SCHEMA: &str = "crosspost-normalize.payload/v0";

/// The tag a rendered dispatch carries.
pub const DISPATCH_SCHEMA: &str = "crosspost-normalize.dispatch/v0";

/// The role an identifier carries when it names a target, re-exported so a caller does not have to
/// remember that it comes from the naming layer.
pub const SUBJECT_ROLE: &str = naming_profile::SUBJECT_ROLE;

/// The vocabulary a table's target identifiers are classified against.
///
/// A `Normalizer` owns a [`Profile`] and the [`Registry`] derived from it, so a target is
/// classified by the naming layer rather than by a pattern written here. It is not `Clone`: a
/// registry is a set of compiled patterns, and a caller who needs a second one builds it from the
/// same profile.
#[derive(Debug)]
pub struct Normalizer {
    profile: Profile,
    registry: Registry,
}

impl Normalizer {
    /// A normalizer for a deployment, from its profile.
    ///
    /// The `subject` role is required up front, because every target in a table is a subject
    /// identifier and a deployment that cannot classify one cannot address a payload at all.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] when the profile does not declare `subject`, or
    /// [`Error::Malformed`] when the profile's own patterns do not compile.
    pub fn new(profile: Profile) -> Result<Self, Error> {
        let registry = profile
            .to_role_registry()
            .map_err(|error| Error::Malformed {
                field: "profile",
                detail: format!("the naming profile's patterns do not compile: {error}"),
            })?;
        let normalizer = Self { profile, registry };
        normalizer.prefix(SUBJECT_ROLE)?;
        Ok(normalizer)
    }

    /// A normalizer that keeps the default shape and names its own estate root.
    ///
    /// `Normalizer::for_estate("acme")` classifies targets under `urn:acme:...`. The estate name
    /// is a root, not an alias: a target minted under another estate is refused, and that is the
    /// point - an identifier should say whose estate it belongs to.
    ///
    /// # Errors
    ///
    /// Whatever [`naming_profile::Profile::default_profile_for_estate`] refuses for the name, and
    /// then whatever [`Normalizer::new`] refuses.
    pub fn for_estate(estate: &str) -> Result<Self, Error> {
        let profile =
            Profile::default_profile_for_estate(estate).map_err(|error| Error::Malformed {
                field: "estate",
                detail: error.to_string(),
            })?;
        Self::new(profile)
    }

    /// A normalizer over the default profile.
    ///
    /// # Errors
    ///
    /// As [`Normalizer::new`].
    pub fn default_profile() -> Result<Self, Error> {
        Self::new(Profile::default_profile())
    }

    /// The profile these targets are classified against.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// The prefix a role's identifiers carry.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] when the profile does not map the role to a prefix.
    pub fn prefix(&self, role: &str) -> Result<&str, Error> {
        self.profile
            .prefix_for(role)
            .ok_or_else(|| Error::UndeclaredRole(role.to_owned()))
    }

    /// Check that a token is a subject identifier under this deployment's root.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] or [`Error::InvalidIdentifier`], naming the naming layer's own
    /// code when it refuses the token.
    pub fn check_target(&self, token: &str) -> Result<(), Error> {
        self.prefix(SUBJECT_ROLE)?;
        if token.is_empty() || token.trim() != token {
            return Err(Error::InvalidIdentifier {
                role: SUBJECT_ROLE.to_owned(),
                token: token.to_owned(),
                detail: "an identifier is a non-empty token with no surrounding whitespace"
                    .to_owned(),
            });
        }
        match self.registry.classify(token) {
            Verdict::Ok {
                role: Some(carried),
                ..
            } if carried == SUBJECT_ROLE => Ok(()),
            Verdict::Ok { role: carried, .. } => Err(Error::InvalidIdentifier {
                role: SUBJECT_ROLE.to_owned(),
                token: token.to_owned(),
                detail: format!(
                    "it carries role {:?}, not {SUBJECT_ROLE:?}",
                    carried.unwrap_or_else(|| "unknown".to_owned())
                ),
            }),
            Verdict::Info { code, detail } | Verdict::Denied { code, detail } => {
                Err(Error::InvalidIdentifier {
                    role: SUBJECT_ROLE.to_owned(),
                    token: token.to_owned(),
                    detail: format!("{code}: {detail}"),
                })
            }
        }
    }

    /// Build a table from entries an operator supplied.
    ///
    /// # Errors
    ///
    /// Whatever [`Table::new`] refuses: an empty table, a target that is not a subject
    /// identifier, one target listed twice, or an entry whose own rule cannot be satisfied.
    pub fn table(&self, entries: Vec<Capability>) -> Result<Table, Error> {
        Table::new(entries, self)
    }

    /// Build a table from a source an operator implemented.
    ///
    /// # Errors
    ///
    /// [`Error::Source`] when the source cannot answer, and then whatever [`Table::new`] refuses
    /// about what it answered.
    pub fn table_from_source(&self, source: &dyn CapabilitySource) -> Result<Table, Error> {
        let entries = source.entries()?;
        self.table(entries)
    }
}

/// Why a table or a submission was refused before any target was planned.
///
/// Every variant carries a stable [`code`](Self::code). These are refusals of the *input* to a
/// plan - a broken table or a post with no body - and they are different from a [`Refusal`],
/// which is one target declining and leaves the other targets alone. A refusal is data a caller
/// reads per target; an error is a call that produced no dispatch at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A required field was absent, empty or whitespace.
    MissingField(&'static str),
    /// A field is shaped in a way the contract does not allow.
    Malformed {
        /// The field that carried it.
        field: &'static str,
        /// What was wrong with it.
        detail: String,
    },
    /// Two entries in the table name one target.
    DuplicateTarget(String),
    /// A table with no targets in it.
    ///
    /// Refused rather than planned as zero payloads: an empty dispatch would read as a plan that
    /// reached everybody.
    EmptyTable,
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
    /// The post being normalised cannot be addressed at all.
    InvalidPost(&'static str),
    /// A capability source could not be read.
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
            Self::Malformed { .. } => "malformed",
            Self::DuplicateTarget(_) => "duplicate_target",
            Self::EmptyTable => "empty_table",
            Self::InvalidIdentifier { .. } => "invalid_identifier",
            Self::UndeclaredRole(_) => "undeclared_role",
            Self::InvalidPost(_) => "invalid_post",
            Self::Source(_) => "source_failure",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingField(name) => write!(f, "required field {name} is missing or empty"),
            Self::Malformed { field, detail } => write!(f, "{field} is malformed: {detail}"),
            Self::DuplicateTarget(target) => write!(
                f,
                "target {target} is listed twice in the capability table; one target has one rule"
            ),
            Self::EmptyTable => f.write_str(
                "the capability table names no targets, so a dispatch from it would reach nobody \
                 while reading as a plan that covered everybody",
            ),
            Self::InvalidIdentifier {
                role,
                token,
                detail,
            } => write!(f, "{token:?} is not a {role} identifier: {detail}"),
            Self::UndeclaredRole(role) => write!(
                f,
                "the naming profile does not declare role {role:?}, so a target carrying it \
                 cannot be classified and is refused rather than passed through unchecked"
            ),
            Self::InvalidPost(field) => write!(
                f,
                "the post cannot be normalised: {field} is missing or empty, and a payload \
                 without it would be delivered as if the post had said it"
            ),
            Self::Source(error) => write!(f, "the capability source could not be read: {error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<SourceError> for Error {
    fn from(error: SourceError) -> Self {
        Self::Source(error)
    }
}

/// Borrow the post a submission carries, refusing a post that cannot be addressed.
pub(crate) fn post_of(submission: &Submission) -> Result<&post_model::Post, Error> {
    let post = &submission.post;
    if post.id.trim().is_empty() {
        return Err(Error::InvalidPost("id"));
    }
    if post.subject.trim().is_empty() {
        return Err(Error::InvalidPost("subject"));
    }
    if post.body.trim().is_empty() {
        return Err(Error::InvalidPost("body"));
    }
    Ok(post)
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

/// The number of characters in a string, in the unit this crate's limits are stated in.
pub(crate) fn char_count(text: &str) -> usize {
    text.chars().count()
}

/// The entries of a table, keyed by target, in identifier order.
pub(crate) type Entries = BTreeMap<String, Capability>;
