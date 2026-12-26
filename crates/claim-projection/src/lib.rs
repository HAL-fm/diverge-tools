//! `claim-projection` - what a verified identity's claims are allowed to become.
//!
//! An identity arrives with claims attached to it: one source says which team someone is in, another
//! says which scope they hold, an agent says what it worked out about them. Handing all of that to a
//! consumer is how a projection becomes a leak, and handing over "the best value" without saying who
//! decided is how it becomes a coin toss. This crate is the place in between: it copies the
//! attributes a declaration allows, from the claim a declared precedence chose, and nothing else.
//!
//! # 1. The whitelist decides what can appear
//!
//! [`Whitelist`] is declared data: a set of [`Group`]s, and within each group the [`AttributeName`]s
//! the output may carry. [`Projector::project`] walks *the whitelist* and asks each claim whether it
//! says anything about the qualifier being visited. An attribute the whitelist does not declare is
//! therefore never read at all - not copied and then removed, not filtered at the end, not blanked -
//! because the loop that builds the output is the whitelist and it cannot reach a name the whitelist
//! does not hold.
//!
//! # 2. The precedence decides which value wins
//!
//! [`Precedence`] is an ordered list of [`SourceId`]s, strongest first. It is data, it is total, and
//! it is stated:
//!
//! - every source that appears in the claim set must be ranked; a claim from an unranked source
//!   refuses the projection ([`Refusal::UnrankedSource`]) instead of being ranked last, because a
//!   default rank is a precedence nobody declared;
//! - a source is ranked at most once, so two sources can never carry the same rank and no comparison
//!   between two of them can be a tie;
//! - the winner is the candidate with the smallest rank, so the merge never consults the order the
//!   claims arrived in. The same claims in any order produce the same [`Projection`], and the same
//!   refusal when they are refused.
//!
//! One tie is left over, and it is the one precedence cannot settle: a single source stating two
//! different values for the same attribute. That is refused ([`Refusal::ConflictingValues`]) rather
//! than resolved by whichever claim happened to be seen first, because a source that has not decided
//! what its answer is has not given one.
//!
//! # 3. A derived attribute is copied from the principal, not from the caller
//!
//! This is the property the crate exists for. A claim says not only what a value is but how it came
//! by it ([`Assertion`]): a value it asserts from evidence it holds, or a value it derived. A caller
//! that writes `derived: {role: admin}` into its claims is stating a role it worked out itself, and
//! nothing about that statement makes it true of the identity.
//!
//! The only thing that makes it true is the verified principal. [`PrincipalAttestation`] is the seam
//! a verification arrives through, and whatever it answers is treated as the principal's own
//! statement. A derived attribute is admitted to the merge only when that statement holds the same
//! attribute at the same value, and what is admitted is the **principal's copy of the value**, never
//! the caller's. A derived attribute the principal does not back is not admitted at all: it is not a
//! candidate with a low rank, it is not a candidate, and [`Projection::stripped`] names the qualifier
//! so an operator can see what was asked for and refused.
//!
//! | the claim | the principal | the output |
//! |---|---|---|
//! | asserted | not consulted | the asserted value |
//! | derived | holds the same attribute at the same value | the principal's value, [`Basis::Backed`] |
//! | derived | holds the attribute at a different value | absent, and in [`Projection::stripped`] |
//! | derived | does not hold the attribute | absent, and in [`Projection::stripped`] |
//! | anything | could not be verified | [`Refusal::AttestationFailed`], and no output |
//!
//! The name and the value are both checked, and that is deliberate: matching on the name alone would
//! let a caller put any value it liked under a name the principal happens to hold, which is the same
//! attack with an extra step. A derivation is a restatement of something the principal holds;
//! anything else is a statement the principal never made.
//!
//! # Made hard to get wrong
//!
//! [`ProjectedAttribute`] and [`Projection`] have private fields, no public constructor and no
//! `From`. The output is assembled from `Admitted`, a private type built in exactly one place - the
//! private `admit` function - and `admit` returns nothing at all for a derived assertion the
//! principal does not back. So there is no value a caller can write down that carries an unbacked
//! derived attribute: the refused value is compared, dropped, and has no type to live in afterwards.
//!
//! # No clock, no ambient authority
//!
//! No time, no file, no socket, no environment. The whitelist and the precedence are values the
//! caller builds, the principal arrives through a trait the caller implements, and the claims are
//! arguments. That is also why the same inputs give the same result under an emulated aarch64 as on
//! the host.
//!
//! # Example
//!
//! ```
//! use claim_projection::{
//!     Assertion, AttestationError, Attribute, AttributeName, Basis, Claim, Group,
//!     GroupDeclaration, Held, Precedence, PrincipalAttestation, Projector, Qualifier, Refusal,
//!     SourceId, SubjectId, Value, Whitelist,
//! };
//! # fn main() -> Result<(), Refusal> {
//! let identity = Group::parse("identity")?;
//! let role = AttributeName::parse("role")?;
//! let team = AttributeName::parse("team")?;
//!
//! // What the output may carry: two attributes of one group, and nothing else.
//! let whitelist = Whitelist::new(vec![GroupDeclaration::new(
//!     identity.clone(),
//!     vec![role.clone(), team.clone()],
//! )])?;
//!
//! // Strongest first. A claim from a source that is not here is refused.
//! let precedence = Precedence::new(vec![
//!     SourceId::parse("directory")?,
//!     SourceId::parse("agent")?,
//! ])?;
//! let projector = Projector::new(whitelist, precedence);
//!
//! // The verified principal: it holds `identity/role` as `admin`, and says nothing about `team`.
//! let held = vec![Held::new(
//!     Qualifier::new(identity.clone(), role.clone()),
//!     Value::text("admin"),
//! )];
//! struct Directory {
//!     held: Vec<Held>,
//! }
//! impl PrincipalAttestation for Directory {
//!     fn held_attributes(&self, _subject: &SubjectId) -> Result<Vec<Held>, AttestationError> {
//!         Ok(self.held.clone())
//!     }
//! }
//!
//! // The caller's claims. `role` is derived and the principal backs it; `team` is derived and the
//! // principal does not, so it cannot reach the output no matter how the claim is written.
//! let claims = vec![Claim::new(
//!     SourceId::parse("agent")?,
//!     identity.clone(),
//!     vec![
//!         Attribute::new(role.clone(), Value::text("admin"), Assertion::Derived),
//!         Attribute::derived(team.clone(), Value::text("core")),
//!     ],
//! )?];
//!
//! let subject = SubjectId::parse("urn:diverge:directory:subject:991")?;
//! let projection = projector.project(&subject, &Directory { held }, &claims)?;
//!
//! assert_eq!(
//!     projection.value(&identity, &role).and_then(Value::as_text),
//!     Some("admin")
//! );
//! assert_eq!(projection.value(&identity, &team), None);
//! assert_eq!(
//!     projection.get(&identity, &role).map(|entry| entry.basis()),
//!     Some(Basis::Backed)
//! );
//! assert_eq!(projection.stripped().len(), 1);
//! # Ok(())
//! # }
//! ```

#![deny(missing_docs)]

use std::fmt;

mod claim;
mod precedence;
mod principal;
mod projection;
mod refusal;
mod segment;
mod whitelist;

pub use claim::{Assertion, Attribute, Claim, Qualifier, Value};
pub use precedence::Precedence;
pub use principal::{AttestationError, Held, PrincipalAttestation};
pub use projection::{Basis, ProjectedAttribute, Projection, Projector};
pub use refusal::Refusal;
pub use segment::{AttributeName, Group, MAX_SEGMENT_LEN, Segment, SourceId};
pub use whitelist::{GroupDeclaration, Whitelist};

/// The longest subject identifier this crate accepts, in bytes.
pub const MAX_SUBJECT_LEN: usize = 255;

/// The identity a projection is about.
///
/// Validated once, at the boundary, so the seam that verifies the identity is only ever handed
/// something that can be a subject: not empty, not whitespace, no control character, no non-ASCII
/// byte, no unbounded length. Compared byte for byte and never normalised - two subjects that differ
/// by a case or a space are two subjects, because folding them together is how one identity's
/// projection ends up attributed to another.
///
/// What a subject identifier is spelled like is the caller's business; this crate only requires that
/// it is one token of printable ASCII.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SubjectId(String);

impl SubjectId {
    /// Read a subject identifier, refusing anything that is not one.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedSubject`] naming the problem: empty, longer than [`MAX_SUBJECT_LEN`]
    /// bytes, a character that is not printable ASCII, or a leading or trailing `/`.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let problem = if text.is_empty() {
            Some("it is empty")
        } else if text.len() > MAX_SUBJECT_LEN {
            Some("it is longer than 255 bytes")
        } else if !text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
            Some("it holds whitespace, a control character or a non-ASCII byte")
        } else if text.starts_with('/') || text.ends_with('/') {
            Some("it begins or ends with '/'")
        } else {
            None
        };
        match problem {
            Some(problem) => Err(Refusal::MalformedSubject {
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self(text.to_owned())),
        }
    }

    /// The identifier as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SubjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
