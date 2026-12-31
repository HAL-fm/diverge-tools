//! One participant, one identifier, many platform claims - and the events that say what happened.
//!
//! In a federation of platforms nobody owns identity. A chat platform knows a subject, a forge knows
//! a login, a mail system knows an address, and each of them will tell you that its own name for a
//! person is *the* name. It is not. The participant is the thing that persists across the platforms,
//! and a record that cannot be told apart from a platform's own row is a record that disappears when
//! the platform does.
//!
//! So this crate keeps two records and one rule between them.
//!
//! * A [`Participant`] is one bounded participant: a canonical identifier, a kind, a lifecycle
//!   status, a mutable label, the grants it holds, and the **identity claims** that other platforms
//!   make about it. A claim is evidence that two platforms are talking about the same who; none of
//!   them is citable as the participant. Ported from `schemas/agent.schema.json`.
//! * A [`ParticipationEvent`] says what a participant did: when, where, in what role, in service of
//!   which step, how it ended, what evidence it left, and which criteria it was judged against. It
//!   points at the participant by canonical identifier and describes no identity of its own. Ported
//!   from `schemas/participation-event.schema.json`.
//! * A [`Ledger`] holds both and enforces the rule: a claim belongs to exactly one participant, and
//!   one participant has exactly one canonical identifier.
//!
//! # The canonical identifier comes from the naming profile
//!
//! Nothing here spells an identifier. [`Rules`] holds a [`naming_profile::Profile`], and every
//! identifier - a participant, an event, a placement, a step, a role, a criterion, a subject - is
//! classified by that profile's registry. [`Rules::mint`] turns a human slug into an identifier and
//! then asks the profile whether the result is one; [`Rules::check`] asks the same question of an
//! identifier somebody else minted. A deployment that is not the one this was ported from supplies
//! its own profile and gets its own vocabulary, and this crate never learns the estate's names.
//!
//! A role the profile does not declare is [`Error::UndeclaredRole`], not an unchecked field: a
//! reference this crate cannot classify is a reference it cannot refuse, and refusing is the point.
//! The default profile declares the roles this crate needs for participants, events, placements,
//! steps, criteria and subjects; it does not declare `role`, so a deployment that records role
//! references adds that binding to its profile, and until it does, a record citing one is refused.
//!
//! # What fails closed, and why
//!
//! - **A missing or empty required field** - the canonical identifier, the kind, the status, the
//!   label, an event's type, instant, placement and outcome, a claim's platform and identifier, a
//!   receipt's instant, actor and action. An empty string is not "absent by another name"; it is a
//!   record that will resolve to nothing.
//! - **A duplicate identity claim** - the same platform identifier listed twice on one participant.
//!   Two identical claims cannot both be evidence, and a consumer matching on the pair would have to
//!   choose between them.
//! - **A conflicting identity claim** - the same platform identifier claimed by two participants, or
//!   a claim whose identifier is another participant's canonical identifier. Either makes "which
//!   participant is this?" a coin toss, which is the one question this crate exists to answer.
//! - **An unknown participant, event or role** - an event citing an identifier the ledger does not
//!   hold, a related event that does not exist, a reference whose role the profile cannot classify.
//! - **An invalid timestamp** - see [`Error::InvalidTimestamp`]. The reference declares
//!   `format: date-time` and its validator does not enforce it; this crate does.
//! - **A schema violation** - a record tagged with another deployment's schema, an identifier that is
//!   not an ASCII token, a list with a repeated member where the contract says `uniqueItems`, a
//!   self-sponsor, a related event that is the event itself, evidence that is not a content address,
//!   a criterion cited without a version.
//! - **A lost write** - [`Error::Conflict`]. The store is a compare-and-swap seam; two writers that
//!   raced produce one winner and one refusal rather than one silent overwrite.
//!
//! # The gotchas the port fixes
//!
//! Each is a cited change, because a port that quietly improves on its source is a port nobody can
//! check:
//!
//! 1. **A record was looked up by its label.** The reference's read surface (`mcp_server.py`) resolves
//!    a participant by the mutable `name` and a file named after it, so a rename moves the record and a
//!    duplicate label shadows one participant with another. Here every lookup is by canonical
//!    identifier: the label is a label, and [`Participant::name`] is documented as mutable for exactly
//!    that reason.
//! 2. **A participant was cited by a bare slug.** The reference's own contract names this as the
//!    defect (`agent_id` "must be a participant id"): a slug nothing outside the repository can
//!    resolve is not a reference. [`Rules::check`] refuses it, and there is a test for it.
//! 3. **`date-time` was declared and unchecked.** See above.
//!
//! # No ambient authority
//!
//! No clock, no environment, no socket, no filesystem. Timestamps arrive as parameters and are
//! checked for shape; the only store is the one a caller passes in, and the in-memory default exists
//! so a test can run without one. This is what lets the same tests run under qemu on arm64.
//!
//! # Example
//!
//! ```
//! use naming_profile::Profile;
//! use participation_record::{
//!     Contract, IdentityClaim, Kind, Ledger, Participant, ParticipationEvent, Rules,
//! };
//!
//! let rules = Rules::new(Profile::default_profile(), Contract::default()).expect("rules");
//! let mut ledger = Ledger::new();
//!
//! let participant =
//!     Participant::new(&rules, "px-1", Kind::Agent, "the first agent").expect("a participant");
//! let participant_id = participant.id.clone();
//! assert!(participant_id.starts_with("diverge:participant:"));
//! ledger
//!     .insert_participant(&rules, participant)
//!     .expect("an identifier nothing holds");
//!
//! // An event attributes circumstance to the participant, by reference.
//! let event = ParticipationEvent::new(
//!     &rules,
//!     "ev-1",
//!     &participant_id,
//!     "reviewed",
//!     "2026-01-02T03:04:05Z",
//!     "diverge:subject.placement:site-a",
//!     "ok",
//! )
//! .expect("an event");
//! ledger.append_event(&rules, event).expect("an appended event");
//! assert_eq!(ledger.events_of(&participant_id).len(), 1);
//!
//! // One platform identifier belongs to exactly one participant.
//! let mut first = Participant::new(&rules, "px-2", Kind::Human, "one").expect("a participant");
//! first
//!     .claims
//!     .push(IdentityClaim::new("chat", "handle-1").expect("a claim"));
//! ledger.insert_participant(&rules, first).expect("a first claim");
//!
//! let mut second = Participant::new(&rules, "px-3", Kind::Human, "two").expect("a participant");
//! second
//!     .claims
//!     .push(IdentityClaim::new("chat", "handle-1").expect("a claim"));
//! let refused = ledger
//!     .insert_participant(&rules, second)
//!     .expect_err("a claim already held");
//! assert_eq!(refused.code(), "conflicting_claim");
//! ```

#![deny(missing_docs)]

use std::collections::BTreeSet;
use std::fmt;

use naming_profile::{Profile, Registry, Verdict};

mod time;

pub mod event;
pub mod store;

pub use event::{ParticipationEvent, Producer, Receipt};
pub use store::{Ledger, MemoryStore, RecordStore, Records, StoreError, StoreRevision};

/// The role a participant's canonical identifier carries.
pub const PARTICIPANT_ROLE: &str = "participant";

/// The role a participation event's identifier carries.
pub const EVENT_ROLE: &str = "event";

/// The role a criterion reference carries.
pub const CRITERION_ROLE: &str = "criterion";

/// The role a step reference carries.
pub const STEP_ROLE: &str = "step";

/// The role a placement reference carries.
pub const PLACEMENT_ROLE: &str = "subject.placement";

/// The role a role reference carries.
///
/// The default profile does not declare it: a deployment that records role references adds the
/// binding, and until then a record citing one is refused rather than passed through unclassified.
pub const ROLE_ROLE: &str = "role";

/// The role the subject identifiers themselves carry, re-exported so a caller does not have to
/// remember that it comes from the naming layer.
pub const SUBJECT_ROLE: &str = naming_profile::SUBJECT_ROLE;

/// How a deployment addresses evidence.
///
/// Evidence is cited by a content address and nothing else. A mutable file name or URL is not
/// evidence: it resolves to whatever is behind it the second time somebody looks. The scheme and the
/// digest algorithm are data, because a deployment is allowed to change them and every citation it
/// already made keeps its meaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceRule {
    /// The scheme, without the `://`.
    pub scheme: String,
    /// The digest algorithm.
    pub algorithm: String,
}

impl EvidenceRule {
    /// A rule for a scheme and a digest algorithm.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for an empty part, [`Error::SchemaViolation`] for one that is not a
    /// lowercase slug.
    pub fn new(scheme: impl Into<String>, algorithm: impl Into<String>) -> Result<Self, Error> {
        let rule = Self {
            scheme: scheme.into(),
            algorithm: algorithm.into(),
        };
        rule.validate()?;
        Ok(rule)
    }

    /// The prefix a reference must carry.
    #[must_use]
    pub fn prefix(&self) -> String {
        format!("{}://{}/", self.scheme, self.algorithm)
    }

    /// Whether a reference is a content address under this rule: the prefix, then 64 lowercase hex.
    #[must_use]
    pub fn accepts(&self, reference: &str) -> bool {
        reference
            .strip_prefix(&self.prefix())
            .is_some_and(|digest| {
                digest.len() == 64
                    && digest
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            })
    }

    fn validate(&self) -> Result<(), Error> {
        for (name, value) in [
            ("evidence.scheme", self.scheme.as_str()),
            ("evidence.algorithm", self.algorithm.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(Error::MissingField(name));
            }
            if !is_slug(value) {
                return Err(Error::SchemaViolation(format!(
                    "{name} {value:?} is not a lowercase slug"
                )));
            }
        }
        Ok(())
    }
}

/// One deployment's contract: the schema tags its records carry and how evidence is addressed.
///
/// The tags are data for the same reason the identifiers are. [`Contract::default`] names this crate,
/// not the estate it was ported from, so a deployment that reuses the crate without renaming anything
/// still records under its own contract string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contract {
    /// The schema tag a participant record carries.
    pub participant_schema: String,
    /// The schema tag a participation event carries.
    pub event_schema: String,
    /// How evidence is addressed.
    pub evidence: EvidenceRule,
}

impl Default for Contract {
    fn default() -> Self {
        Self {
            participant_schema: "participation-record.participant/v0".to_owned(),
            event_schema: "participation-record.event/v0".to_owned(),
            evidence: EvidenceRule {
                scheme: "artifact".to_owned(),
                algorithm: "sha256".to_owned(),
            },
        }
    }
}

impl Contract {
    /// A contract for two schema tags and an evidence rule.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for an empty tag, [`Error::SchemaViolation`] for a tag that is not
    /// `<name>/v<digits>`, or for an evidence rule that does not validate.
    pub fn new(
        participant_schema: impl Into<String>,
        event_schema: impl Into<String>,
        evidence: EvidenceRule,
    ) -> Result<Self, Error> {
        let contract = Self {
            participant_schema: participant_schema.into(),
            event_schema: event_schema.into(),
            evidence,
        };
        contract.validate()?;
        Ok(contract)
    }

    /// Check the contract a deployment configured.
    ///
    /// # Errors
    ///
    /// As [`Contract::new`]. A `Contract` built by hand has public fields, so this is the gate that
    /// keeps a hand-built one honest: [`Rules::new`] runs it before anything is recorded.
    pub fn validate(&self) -> Result<(), Error> {
        for (name, value) in [
            ("participant_schema", self.participant_schema.as_str()),
            ("event_schema", self.event_schema.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(Error::MissingField(name));
            }
            if !is_schema_tag(value) {
                return Err(Error::SchemaViolation(format!(
                    "{name} {value:?} is not <name>/v<digits>"
                )));
            }
        }
        self.evidence.validate()
    }
}

/// The vocabulary a record is written against, and the only authority on what an identifier is.
///
/// A `Rules` owns a [`Profile`] and the [`Registry`] derived from it, so a token is classified by the
/// naming layer rather than by a pattern written here. It is not `Clone`: a registry is a set of
/// compiled patterns, and a caller who needs a second one builds it from the same profile.
#[derive(Debug)]
pub struct Rules {
    profile: Profile,
    registry: Registry,
    contract: Contract,
}

impl Rules {
    /// Rules for a deployment: its profile and its contract.
    ///
    /// Two roles are required up front, `participant` and `event`, because every record in this crate
    /// carries one and a deployment that cannot classify them cannot record anything. Every other
    /// role is required lazily, when a record actually cites it, and is refused as
    /// [`Error::UndeclaredRole`] at that point.
    ///
    /// # Errors
    ///
    /// [`Error::SchemaViolation`] when the contract or the profile's patterns do not validate, or
    /// [`Error::UndeclaredRole`] when the profile does not declare `participant` or `event`.
    pub fn new(profile: Profile, contract: Contract) -> Result<Self, Error> {
        contract.validate()?;
        let registry = profile.to_role_registry().map_err(|error| {
            Error::SchemaViolation(format!(
                "the naming profile's patterns do not compile: {error}"
            ))
        })?;
        let rules = Self {
            profile,
            registry,
            contract,
        };
        rules.prefix(PARTICIPANT_ROLE)?;
        rules.prefix(EVENT_ROLE)?;
        Ok(rules)
    }

    /// The profile these rules classify with.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// The contract these rules record under.
    #[must_use]
    pub fn contract(&self) -> &Contract {
        &self.contract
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

    /// Mint the canonical identifier for a slug under a role.
    ///
    /// The slug is normalised - lowercased, punctuation folded to `-`, runs collapsed, leading and
    /// trailing separators trimmed - and then the *profile* decides whether the result is an
    /// identifier. The normalisation only widens what a caller may type; it is not a second grammar.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] for a role the profile does not declare, or
    /// [`Error::InvalidIdentifier`] when the slug normalises to nothing or to something the profile's
    /// own pattern refuses.
    pub fn mint(&self, role: &str, slug: &str) -> Result<String, Error> {
        let prefix = self.prefix(role)?;
        let normalised = normalise_slug(slug);
        if normalised.is_empty() {
            return Err(Error::InvalidIdentifier {
                role: role.to_owned(),
                token: slug.to_owned(),
                detail: format!(
                    "the slug normalises to nothing; expected at least one ASCII letter or digit for {role:?}"
                ),
            });
        }
        let token = format!("{prefix}{normalised}");
        self.check(role, &token)?;
        Ok(token)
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

    /// Check a criterion reference: a criterion identifier, then a version.
    ///
    /// The version is part of the reference on purpose. A receipt that cites an unversioned standard
    /// lets a later revision silently change what a past judgement meant, so `@v<digits>` is
    /// required and the identifier in front of it is classified like any other.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] or [`Error::InvalidCriterion`].
    pub fn criterion(&self, token: &str) -> Result<(), Error> {
        let prefix = self.prefix(CRITERION_ROLE)?;
        let Some((bare, version)) = token.rsplit_once('@') else {
            return Err(Error::InvalidCriterion(format!(
                "{token:?} has no @v<digits> version suffix; citing an unversioned standard lets a \
                 revision change what a past judgement meant"
            )));
        };
        let digits = version.strip_prefix('v').unwrap_or_default();
        if digits.is_empty()
            || digits.len() > 9
            || !digits.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err(Error::InvalidCriterion(format!(
                "{token:?} does not end in @v<digits>"
            )));
        }
        if !bare.starts_with(prefix) {
            return Err(Error::InvalidCriterion(format!(
                "{token:?} does not cite a criterion under {prefix:?}"
            )));
        }
        self.check(CRITERION_ROLE, bare)
            .map_err(|error| Error::InvalidCriterion(error.to_string()))
    }

    /// Check an evidence reference against the contract's address rule.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidEvidence`] when it is not a content address under the configured rule.
    pub fn evidence(&self, token: &str) -> Result<(), Error> {
        let rule = &self.contract.evidence;
        if rule.accepts(token) {
            Ok(())
        } else {
            Err(Error::InvalidEvidence(format!(
                "{token:?} is not a content address under {}{{64 hex}}; hold the artifact and cite \
                 the digest rather than a name that can be rewritten",
                rule.prefix()
            )))
        }
    }
}

/// Which class of bounded participant this is.
///
/// Classes are descriptions, not a partition: a programme, a process, a flower and a bee are all
/// participants, and the label says what a participant is doing rather than whether it may
/// participate. `Process` is a class because a process that decides what a tenant is told about its
/// own systems is accountable for that decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A person.
    Human,
    /// A software agent.
    Agent,
    /// A running process with consequences.
    Process,
    /// A plant.
    Plant,
    /// An animal.
    Animal,
    /// A place that participates.
    Place,
}

impl Kind {
    /// Every kind, in the order the contract lists them.
    pub const ALL: [Self; 6] = [
        Self::Human,
        Self::Agent,
        Self::Process,
        Self::Plant,
        Self::Animal,
        Self::Place,
    ];

    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Agent => "agent",
            Self::Process => "process",
            Self::Plant => "plant",
            Self::Animal => "animal",
            Self::Place => "place",
        }
    }

    /// Read the wire spelling, refusing anything outside the contract's enum.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownKind`].
    pub fn parse(text: &str) -> Result<Self, Error> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .ok_or_else(|| Error::UnknownKind(text.to_owned()))
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A participant's lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Status {
    /// Running, or available to run.
    Active,
    /// Held in cold storage, or recorded before it is instantiated again.
    Archived,
    /// A decision is owed.
    PendingReview,
    /// Stopped on purpose, pending a decision.
    Suspended,
    /// Done; kept for the record.
    Retired,
}

impl Status {
    /// Every status, in the order the contract lists them.
    pub const ALL: [Self; 5] = [
        Self::Active,
        Self::Archived,
        Self::PendingReview,
        Self::Suspended,
        Self::Retired,
    ];

    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Archived => "archived",
            Self::PendingReview => "pending-review",
            Self::Suspended => "suspended",
            Self::Retired => "retired",
        }
    }

    /// Read the wire spelling, refusing anything outside the contract's enum.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownStatus`].
    pub fn parse(text: &str) -> Result<Self, Error> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == text)
            .ok_or_else(|| Error::UnknownStatus(text.to_owned()))
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Who answers for a participant's existence and authority.
///
/// Usually another participant. The contract carries one declared exception - a founding participant
/// that no other participant preceded, whose sponsor is the system's thinker rather than a record -
/// and it is a variant rather than a free string so the exception stays closed: one case, one name,
/// no field that a sponsor could be described in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sponsor {
    /// Another participant, by canonical identifier.
    Participant(String),
    /// The declared exception: no participant preceded this one.
    Founding,
}

impl Sponsor {
    /// A sponsor that is a participant.
    #[must_use]
    pub fn participant(id: impl Into<String>) -> Self {
        Self::Participant(id.into())
    }

    /// The one participant with no participant before it.
    #[must_use]
    pub const fn founding() -> Self {
        Self::Founding
    }

    fn validate(&self, rules: &Rules, sponsored: &str) -> Result<(), Error> {
        match self {
            Self::Founding => Ok(()),
            Self::Participant(id) => {
                if id.trim().is_empty() {
                    return Err(Error::MissingField("sponsor"));
                }
                rules.check(PARTICIPANT_ROLE, id)?;
                if id == sponsored {
                    return Err(Error::SchemaViolation(
                        "a participant cannot sponsor itself: the sponsor is who answers for it"
                            .to_owned(),
                    ));
                }
                Ok(())
            }
        }
    }
}

/// One platform's claim about who a participant is there.
///
/// A claim is evidence, not a name. It says "on this platform, this participant is known by this
/// identifier", and it is exactly as trustworthy as the platform that issued it - which is why the
/// record also keeps when the claim was last verified, and why nothing cites a claim where it should
/// cite the participant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityClaim {
    /// The platform the claim is valid on, as a lowercase slug.
    pub platform: String,
    /// The identifier that platform uses.
    pub identifier: String,
    /// When the claim was last verified, as RFC 3339.
    pub verified_at: Option<String>,
    /// A note for whoever reads this next.
    pub note: Option<String>,
}

impl IdentityClaim {
    /// A claim about a platform identifier.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for an empty platform or identifier, or [`Error::SchemaViolation`]
    /// for a platform that is not a slug or an identifier that is not an ASCII token.
    pub fn new(platform: impl Into<String>, identifier: impl Into<String>) -> Result<Self, Error> {
        let claim = Self {
            platform: platform.into(),
            identifier: identifier.into(),
            verified_at: None,
            note: None,
        };
        claim.validate()?;
        Ok(claim)
    }

    /// Record when the claim was last verified.
    #[must_use]
    pub fn verified_at(mut self, at: impl Into<String>) -> Self {
        self.verified_at = Some(at.into());
        self
    }

    /// Attach a note.
    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// Check the claim on its own.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`], [`Error::SchemaViolation`] or [`Error::InvalidTimestamp`].
    pub fn validate(&self) -> Result<(), Error> {
        if self.platform.trim().is_empty() {
            return Err(Error::MissingField("identity_claims.platform"));
        }
        if !is_slug(&self.platform) {
            return Err(Error::SchemaViolation(format!(
                "identity_claims.platform {:?} is not a lowercase slug; it names a platform, not a \
                 sentence",
                self.platform
            )));
        }
        if self.identifier.trim().is_empty() {
            return Err(Error::MissingField("identity_claims.identifier"));
        }
        if !is_ascii_token(&self.identifier) {
            return Err(Error::SchemaViolation(format!(
                "identity_claims.identifier {:?} is not an ASCII token without whitespace or \
                 control characters",
                self.identifier
            )));
        }
        if self.identifier.len() > 512 {
            return Err(Error::SchemaViolation(format!(
                "identity_claims.identifier is {} bytes; a platform identifier longer than 512 is \
                 not a claim, it is a payload",
                self.identifier.len()
            )));
        }
        if let Some(at) = &self.verified_at {
            if at.trim().is_empty() {
                return Err(Error::MissingField("identity_claims.verified_at"));
            }
            time::check("identity_claims.verified_at", at)?;
        }
        Ok(())
    }
}

/// When a participant was last looked at, and when it is owed the next look.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Review {
    /// The last review, as RFC 3339.
    pub last_reviewed_at: Option<String>,
    /// The next review owed, as RFC 3339.
    pub next_review_at: Option<String>,
    /// Who reviewed it, by canonical identifier.
    pub reviewer: Option<String>,
}

impl Review {
    /// An empty review block.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Record the last review.
    #[must_use]
    pub fn reviewed_at(mut self, at: impl Into<String>) -> Self {
        self.last_reviewed_at = Some(at.into());
        self
    }

    /// Record the next review owed.
    #[must_use]
    pub fn due_at(mut self, at: impl Into<String>) -> Self {
        self.next_review_at = Some(at.into());
        self
    }

    /// Record who reviewed it.
    #[must_use]
    pub fn by(mut self, reviewer: impl Into<String>) -> Self {
        self.reviewer = Some(reviewer.into());
        self
    }

    /// Check the review block.
    ///
    /// The two instants are not compared. They are RFC 3339 strings, and two strings with different
    /// offsets sort in text order rather than in time order; ordering them needs a civil-calendar
    /// conversion this crate deliberately does not own. A consumer with a clock does that.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`], [`Error::InvalidTimestamp`] or [`Error::InvalidIdentifier`].
    pub fn validate(&self, rules: &Rules) -> Result<(), Error> {
        for (name, value) in [
            ("review.last_reviewed_at", &self.last_reviewed_at),
            ("review.next_review_at", &self.next_review_at),
        ] {
            if let Some(text) = value {
                if text.trim().is_empty() {
                    return Err(Error::MissingField(name));
                }
                time::check(name, text)?;
            }
        }
        if let Some(reviewer) = &self.reviewer {
            if reviewer.trim().is_empty() {
                return Err(Error::MissingField("review.reviewer"));
            }
            rules.check(PARTICIPANT_ROLE, reviewer)?;
        }
        Ok(())
    }
}

/// One bounded participant: the record that persists across platforms.
///
/// Ported from `schemas/agent.schema.json`. The canonical identifier is opaque and stable - a rename
/// changes [`name`](Self::name), never [`id`](Self::id), and every other record cites the identifier.
///
/// # Building
///
/// [`Participant::new`] mints the identifier from a slug through [`Rules::mint`] and validates what it
/// built; [`Participant::with_id`] adopts an identifier minted elsewhere and classifies it. The
/// `with_*` methods add fields and do not re-validate, because a builder that refuses in the middle of
/// a chain is a builder nobody can read. The gate is [`Participant::validate`], which
/// [`Ledger::insert_participant`] runs before anything is stored, so an invalid record cannot be
/// recorded even if a builder chain skipped a check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    /// The contract tag this record was written against.
    pub schema: String,
    /// The canonical identifier, minted through the naming profile.
    pub id: String,
    /// Which class of participant this is.
    pub kind: Kind,
    /// The lifecycle status.
    pub status: Status,
    /// A human-readable label. Mutable by design; nothing cites it.
    pub name: String,
    /// The implementation behind an agent or process, when there is one.
    pub runtime: Option<String>,
    /// Why this participant exists.
    pub purpose: Option<String>,
    /// Who answers for it.
    pub sponsor: Option<Sponsor>,
    /// Where it runs, as placements.
    pub placements: Vec<String>,
    /// Roles it holds, as role records.
    pub roles: Vec<String>,
    /// Platform-local identifiers it is known by elsewhere.
    pub claims: Vec<IdentityClaim>,
    /// Opaque references to authority granted elsewhere. This crate grants nothing.
    pub grants: Vec<String>,
    /// What it must not do. A boundary, not a permission list.
    pub prohibitions: Vec<String>,
    /// The review block, when one is recorded.
    pub review: Option<Review>,
    /// Evidence about the participant itself, by content address.
    pub evidence: Vec<String>,
    /// Notes for whoever reads this next.
    pub notes: Vec<String>,
}

impl Participant {
    /// A participant whose canonical identifier is minted from a slug.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for an empty label, or whatever [`Rules::mint`] refuses.
    pub fn new(
        rules: &Rules,
        slug: &str,
        kind: Kind,
        name: impl Into<String>,
    ) -> Result<Self, Error> {
        let id = rules.mint(PARTICIPANT_ROLE, slug)?;
        Self::assemble(rules, id, kind, name)
    }

    /// A participant whose canonical identifier already exists.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for an empty label, or [`Error::InvalidIdentifier`] when the
    /// identifier is not a participant identifier under this deployment's profile.
    pub fn with_id(
        rules: &Rules,
        id: impl Into<String>,
        kind: Kind,
        name: impl Into<String>,
    ) -> Result<Self, Error> {
        let id = id.into();
        rules.check(PARTICIPANT_ROLE, &id)?;
        Self::assemble(rules, id, kind, name)
    }

    fn assemble(
        rules: &Rules,
        id: String,
        kind: Kind,
        name: impl Into<String>,
    ) -> Result<Self, Error> {
        let participant = Self {
            schema: rules.contract().participant_schema.clone(),
            id,
            kind,
            status: Status::Active,
            name: name.into(),
            runtime: None,
            purpose: None,
            sponsor: None,
            placements: Vec::new(),
            roles: Vec::new(),
            claims: Vec::new(),
            grants: Vec::new(),
            prohibitions: Vec::new(),
            review: None,
            evidence: Vec::new(),
            notes: Vec::new(),
        };
        participant.validate(rules)?;
        Ok(participant)
    }

    /// Set the lifecycle status.
    #[must_use]
    pub fn with_status(mut self, status: Status) -> Self {
        self.status = status;
        self
    }

    /// Record the implementation behind the participant.
    #[must_use]
    pub fn with_runtime(mut self, runtime: impl Into<String>) -> Self {
        self.runtime = Some(runtime.into());
        self
    }

    /// Record why the participant exists.
    #[must_use]
    pub fn with_purpose(mut self, purpose: impl Into<String>) -> Self {
        self.purpose = Some(purpose.into());
        self
    }

    /// Record who answers for the participant.
    #[must_use]
    pub fn with_sponsor(mut self, sponsor: Sponsor) -> Self {
        self.sponsor = Some(sponsor);
        self
    }

    /// Add where the participant runs.
    #[must_use]
    pub fn with_placement(mut self, placement: impl Into<String>) -> Self {
        self.placements.push(placement.into());
        self
    }

    /// Add a role the participant holds.
    #[must_use]
    pub fn with_role(mut self, role: impl Into<String>) -> Self {
        self.roles.push(role.into());
        self
    }

    /// Add a platform's claim about the participant.
    #[must_use]
    pub fn with_claim(mut self, claim: IdentityClaim) -> Self {
        self.claims.push(claim);
        self
    }

    /// Add a reference to authority granted elsewhere.
    #[must_use]
    pub fn with_grant(mut self, grant: impl Into<String>) -> Self {
        self.grants.push(grant.into());
        self
    }

    /// Add something the participant must not do.
    #[must_use]
    pub fn with_prohibition(mut self, prohibition: impl Into<String>) -> Self {
        self.prohibitions.push(prohibition.into());
        self
    }

    /// Record the review block.
    #[must_use]
    pub fn with_review(mut self, review: Review) -> Self {
        self.review = Some(review);
        self
    }

    /// Add evidence about the participant itself.
    #[must_use]
    pub fn with_evidence(mut self, reference: impl Into<String>) -> Self {
        self.evidence.push(reference.into());
        self
    }

    /// Add a note.
    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }

    /// Whether this participant carries a claim.
    #[must_use]
    pub fn holds_claim(&self, platform: &str, identifier: &str) -> bool {
        self.claims
            .iter()
            .any(|claim| claim.platform == platform && claim.identifier == identifier)
    }

    /// Every claim this participant makes on one platform.
    #[must_use]
    pub fn claims_on(&self, platform: &str) -> Vec<&IdentityClaim> {
        self.claims
            .iter()
            .filter(|claim| claim.platform == platform)
            .collect()
    }

    /// Check the whole record.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`], [`Error::SchemaViolation`], [`Error::InvalidIdentifier`],
    /// [`Error::InvalidEvidence`], [`Error::InvalidTimestamp`], [`Error::DuplicateClaim`],
    /// [`Error::UndeclaredRole`] or [`Error::UnknownKind`]/[`Error::UnknownStatus`] when a status or
    /// kind was read from data.
    pub fn validate(&self, rules: &Rules) -> Result<(), Error> {
        // ported: schemas/agent.schema.json (required: schema, id, kind, status, name)
        if self.schema.trim().is_empty() {
            return Err(Error::MissingField("schema"));
        }
        if self.schema != rules.contract().participant_schema {
            return Err(Error::SchemaViolation(format!(
                "the record was written against {:?}, and this deployment records {:?}",
                self.schema,
                rules.contract().participant_schema
            )));
        }
        if self.id.trim().is_empty() {
            return Err(Error::MissingField("id"));
        }
        rules.check(PARTICIPANT_ROLE, &self.id)?;
        if self.name.trim().is_empty() {
            return Err(Error::MissingField("name"));
        }
        if let Some(sponsor) = &self.sponsor {
            sponsor.validate(rules, &self.id)?;
        }
        for placement in &self.placements {
            if placement.trim().is_empty() {
                return Err(Error::MissingField("placements"));
            }
            rules.check(PLACEMENT_ROLE, placement)?;
        }
        unique("placements", &self.placements)?;
        for role in &self.roles {
            if role.trim().is_empty() {
                return Err(Error::MissingField("roles"));
            }
            rules.check(ROLE_ROLE, role)?;
        }
        unique("roles", &self.roles)?;
        for reference in &self.evidence {
            if reference.trim().is_empty() {
                return Err(Error::MissingField("evidence"));
            }
            rules.evidence(reference)?;
        }
        unique("evidence", &self.evidence)?;
        for grant in &self.grants {
            require("grants", grant)?;
        }
        unique("grants", &self.grants)?;
        for prohibition in &self.prohibitions {
            require("prohibitions", prohibition)?;
        }
        unique("prohibitions", &self.prohibitions)?;
        for note in &self.notes {
            require("notes", note)?;
        }
        let mut seen: BTreeSet<(&str, &str)> = BTreeSet::new();
        for claim in &self.claims {
            claim.validate()?;
            if !seen.insert((claim.platform.as_str(), claim.identifier.as_str())) {
                return Err(Error::DuplicateClaim {
                    platform: claim.platform.clone(),
                    identifier: claim.identifier.clone(),
                });
            }
        }
        if let Some(review) = &self.review {
            review.validate(rules)?;
        }
        Ok(())
    }
}

/// Why a record, a reference or a write was refused.
///
/// Every variant carries a stable [`code`](Self::code): a refusal is consumed by a caller that has to
/// route it, and a code that moves between releases is a routing table that silently stops working.
/// A new refusal gets a new code; none is renamed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A required field was absent, empty or whitespace.
    MissingField(&'static str),
    /// The record does not conform to the contract's shape.
    SchemaViolation(String),
    /// A timestamp is not RFC 3339, or names an instant that does not exist.
    InvalidTimestamp {
        /// The field that carried it.
        field: &'static str,
        /// The text that was refused.
        text: String,
        /// The first thing wrong with it.
        problem: &'static str,
    },
    /// A token is not an identifier of the role it was used as.
    InvalidIdentifier {
        /// The role the token was used as.
        role: String,
        /// The token.
        token: String,
        /// What the naming layer said, or what was wrong with the token's shape.
        detail: String,
    },
    /// A reference is not a content address.
    InvalidEvidence(String),
    /// A criterion reference is not a versioned criterion identifier.
    InvalidCriterion(String),
    /// A role the record cites is not declared by the naming profile.
    UndeclaredRole(String),
    /// The participant's kind is not in the contract's enum.
    UnknownKind(String),
    /// The participant's status is not in the contract's enum.
    UnknownStatus(String),
    /// The ledger already holds a participant under this identifier.
    DuplicateParticipant(String),
    /// The ledger already holds an event under this identifier.
    DuplicateEvent(String),
    /// One participant lists the same platform identifier twice.
    DuplicateClaim {
        /// The platform the claim is on.
        platform: String,
        /// The identifier claimed.
        identifier: String,
    },
    /// Two participants claim the same platform identifier, or a claim is another participant's
    /// canonical identifier.
    ConflictingClaim {
        /// The platform the claim is on.
        platform: String,
        /// The identifier claimed.
        identifier: String,
        /// The participant that already holds it.
        held_by: String,
        /// The participant that tried to claim it.
        claimed_by: String,
    },
    /// An event cites a participant the ledger does not hold.
    UnknownParticipant(String),
    /// An event cites another event the ledger does not hold.
    UnknownEvent(String),
    /// The store could not be read or written.
    Store(StoreError),
    /// Another writer landed first, so this write was not applied.
    Conflict,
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
            Self::InvalidTimestamp { .. } => "invalid_timestamp",
            Self::InvalidIdentifier { .. } => "invalid_identifier",
            Self::InvalidEvidence(_) => "invalid_evidence",
            Self::InvalidCriterion(_) => "invalid_criterion",
            Self::UndeclaredRole(_) => "undeclared_role",
            Self::UnknownKind(_) => "unknown_kind",
            Self::UnknownStatus(_) => "unknown_status",
            Self::DuplicateParticipant(_) => "duplicate_participant",
            Self::DuplicateEvent(_) => "duplicate_event",
            Self::DuplicateClaim { .. } => "duplicate_claim",
            Self::ConflictingClaim { .. } => "conflicting_claim",
            Self::UnknownParticipant(_) => "unknown_participant",
            Self::UnknownEvent(_) => "unknown_event",
            Self::Store(_) => "store_failure",
            Self::Conflict => "store_conflict",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingField(name) => write!(f, "required field {name} is missing or empty"),
            Self::SchemaViolation(detail) => {
                write!(f, "the record violates the contract: {detail}")
            }
            Self::InvalidTimestamp {
                field,
                text,
                problem,
            } => write!(f, "{field} {text:?} is not an RFC 3339 instant: {problem}"),
            Self::InvalidIdentifier {
                role,
                token,
                detail,
            } => write!(f, "{token:?} is not a {role} identifier: {detail}"),
            Self::InvalidEvidence(detail) => f.write_str(detail),
            Self::InvalidCriterion(detail) => f.write_str(detail),
            Self::UndeclaredRole(role) => write!(
                f,
                "the naming profile does not declare role {role:?}, so a reference carrying it \
                 cannot be classified and is refused rather than passed through unchecked"
            ),
            Self::UnknownKind(text) => {
                write!(
                    f,
                    "unknown participant kind {text:?}; expected one of the six"
                )
            }
            Self::UnknownStatus(text) => {
                write!(
                    f,
                    "unknown participant status {text:?}; expected one of the five"
                )
            }
            Self::DuplicateParticipant(id) => {
                write!(f, "the ledger already holds a participant under {id}")
            }
            Self::DuplicateEvent(id) => write!(
                f,
                "the ledger already holds an event under {id}; events are append-only"
            ),
            Self::DuplicateClaim {
                platform,
                identifier,
            } => write!(
                f,
                "the participant lists {platform}:{identifier} twice; two identical claims cannot \
                 both be evidence"
            ),
            Self::ConflictingClaim {
                platform,
                identifier,
                held_by,
                claimed_by,
            } => write!(
                f,
                "{platform}:{identifier} is claimed by {claimed_by} and already held by {held_by}; \
                 one claim belongs to exactly one participant"
            ),
            Self::UnknownParticipant(id) => {
                write!(
                    f,
                    "no participant {id} in the ledger; a reference must resolve"
                )
            }
            Self::UnknownEvent(id) => {
                write!(
                    f,
                    "no event {id} in the ledger; a related event must resolve"
                )
            }
            Self::Store(error) => write!(f, "the store refused the operation: {error}"),
            Self::Conflict => write!(
                f,
                "another write landed first, so this one was not applied; reload and decide again"
            ),
        }
    }
}

impl std::error::Error for Error {}

impl From<StoreError> for Error {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// Whether a string is a lowercase slug: `[a-z0-9][a-z0-9._-]*`, at most 63 bytes.
fn is_slug(text: &str) -> bool {
    let mut bytes = text.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {}
        _ => return false,
    }
    text.len() <= 63
        && bytes.all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
        })
}

/// Whether a string is a printable ASCII token: no spaces, no control characters.
fn is_ascii_token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
}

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
        } else if matches!(character, '-' | '_' | '.') {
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
    while out.ends_with('-') || out.ends_with('_') || out.ends_with('.') {
        out.pop();
    }
    let trimmed = out.trim_start_matches(|character: char| !character.is_ascii_alphanumeric());
    trimmed.to_owned()
}

/// Refuse an empty required string, naming the field.
fn require(field: &'static str, value: &str) -> Result<(), Error> {
    if value.trim().is_empty() {
        Err(Error::MissingField(field))
    } else {
        Ok(())
    }
}

/// Refuse a list with a repeated member, which the contract writes as `uniqueItems: true`.
fn unique(field: &'static str, items: &[String]) -> Result<(), Error> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for item in items {
        if !seen.insert(item.as_str()) {
            return Err(Error::SchemaViolation(format!(
                "{field} lists {item:?} more than once"
            )));
        }
    }
    Ok(())
}
