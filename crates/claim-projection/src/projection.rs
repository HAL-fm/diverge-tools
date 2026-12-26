//! The projection: the whitelist walked, the precedence applied, the output assembled.
//!
//! [`Projector::project`] is the one function that builds a [`Projection`], and it does the three
//! things this crate exists for in a fixed order:
//!
//! 1. It checks the precedence is total over the sources present. This is pure: it reads the claims
//!    and the declared ranks and calls no seam. Nothing is copied before it passes.
//! 2. It reads the verified principal, once, and keys the answer by attribute.
//! 3. It walks the whitelist - not the claims - and for each declared qualifier collects the
//!    candidates, refuses a source that contradicts itself, and takes the smallest rank.
//!
//! # The one construction path
//!
//! [`ProjectedAttribute`] and [`Projection`] have private fields, no public constructor and no
//! `From`. The output is assembled from `Admitted`, a private type whose private fields are set in
//! exactly one place: the private `admit` function below. `admit` returns an [`Admission`], and for
//! a derived assertion it returns `Admission::Admitted` only when the principal holds the same
//! qualifier at the same value - and then the value it admits is the **principal's copy**, looked
//! up from the attestation, not the value the caller wrote. The caller's value is compared and
//! dropped.
//!
//! So an unbacked derived attribute has no route into a projection at all. It is not a candidate
//! that loses, it is not a value that is later removed: it never becomes an `Admitted`, no
//! `ProjectedAttribute` is built from it, and there is no other constructor for either type on this
//! crate's surface. The qualifier is recorded in [`Projection::stripped`] so an operator can see it
//! was asked for and refused, and no value of it is kept anywhere.
//!
//! # Determinism
//!
//! The output is ordered by qualifier, the winner is chosen by rank, and the sources are ranked
//! distinctly, so the order the claims arrived in cannot reach the output or the refusal. Two
//! permutations of one claim set project to the same [`Projection`], and when they are refused they
//! are refused with the same [`Refusal`].

use std::collections::BTreeSet;
use std::fmt;

use crate::Refusal;
use crate::SubjectId;
use crate::claim::{Assertion, Attribute, Claim, Qualifier, Value};
use crate::precedence::Precedence;
use crate::principal::{Attestation, PrincipalAttestation};
use crate::segment::{AttributeName, Group, SourceId};
use crate::whitelist::Whitelist;

/// How a projected value got into the output.
///
/// Carried on every [`ProjectedAttribute`] so a reader of a projection can tell, afterwards, whether
/// the value was a claim's own evidence or a derivation the verified principal backed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Basis {
    /// The winning claim asserted the value from its own evidence. The principal was not consulted.
    Asserted,
    /// The winning claim derived the value and the verified principal holds the same attribute at
    /// the same value. The projected value is the principal's copy of it.
    Backed,
}

impl Basis {
    /// The word for this basis, for a log line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Asserted => "asserted",
            Self::Backed => "backed",
        }
    }
}

impl fmt::Display for Basis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One attribute in a projection: where it won from, at what rank, and on what basis.
///
/// Read-only, with private fields and no public constructor. See the module documentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedAttribute {
    qualifier: Qualifier,
    value: Value,
    source: SourceId,
    rank: usize,
    basis: Basis,
}

impl ProjectedAttribute {
    /// Build a projected attribute from an admitted candidate.
    ///
    /// Private on purpose: the only value that can be passed here is an `Admitted`, which only
    /// `admit` builds, and `admit` builds one for a derived assertion only where the verified
    /// principal holds the same value.
    fn from_admitted(admitted: Admitted) -> Self {
        Self {
            qualifier: admitted.qualifier,
            value: admitted.value,
            source: admitted.source,
            rank: admitted.rank,
            basis: admitted.basis,
        }
    }

    /// The attribute this entry is about.
    #[must_use]
    pub const fn qualifier(&self) -> &Qualifier {
        &self.qualifier
    }

    /// The group half of the qualifier.
    #[must_use]
    pub const fn group(&self) -> &Group {
        self.qualifier.group()
    }

    /// The attribute half of the qualifier.
    #[must_use]
    pub const fn attribute(&self) -> &AttributeName {
        self.qualifier.attribute()
    }

    /// The value that won.
    #[must_use]
    pub const fn value(&self) -> &Value {
        &self.value
    }

    /// The source whose claim won.
    #[must_use]
    pub const fn source(&self) -> &SourceId {
        &self.source
    }

    /// The rank the winning source carries under the declared precedence, `0` being the strongest.
    ///
    /// Carried so a reader can see why this value beat the others without re-reading the precedence.
    #[must_use]
    pub const fn precedence_rank(&self) -> usize {
        self.rank
    }

    /// How the winning value got in.
    #[must_use]
    pub const fn basis(&self) -> Basis {
        self.basis
    }
}

/// One candidate value for one whitelisted qualifier.
///
/// Private, with private fields, built only by `admit`, and consumed only by
/// [`ProjectedAttribute::from_admitted`]. That is the property that keeps an unbacked derived value
/// out of the output: there is no type on this crate's surface that can hold one.
#[derive(Debug, Clone)]
struct Admitted {
    qualifier: Qualifier,
    value: Value,
    source: SourceId,
    rank: usize,
    basis: Basis,
}

impl Admitted {
    fn source(&self) -> &SourceId {
        &self.source
    }

    fn value(&self) -> &Value {
        &self.value
    }

    fn rank(&self) -> usize {
        self.rank
    }
}

/// What `admit` decided about one attribute.
enum Admission {
    /// A value the merge may consider.
    Admitted(Admitted),
    /// A derived assertion the principal does not back: no value is kept, only the fact that one was
    /// asked for.
    Unbacked,
}

/// Admit or drop one attribute of one claim.
///
/// This is the single place a value enters the merge, and the single place a derived value is
/// allowed in. An asserted value is admitted as it stands. A derived value is admitted only when the
/// principal holds the same qualifier at the same value, and what is admitted is the principal's copy
/// out of the attestation - the caller's copy is compared and dropped, so even a mistaken comparison
/// here could not put a caller's value into the output.
fn admit(
    attestation: &Attestation,
    source: &SourceId,
    rank: usize,
    qualifier: &Qualifier,
    attribute: &Attribute,
) -> Admission {
    match attribute.assertion() {
        Assertion::Asserted => Admission::Admitted(Admitted {
            qualifier: qualifier.clone(),
            value: attribute.value().clone(),
            source: source.clone(),
            rank,
            basis: Basis::Asserted,
        }),
        Assertion::Derived => match attestation.value_of(qualifier) {
            Some(held) if held == attribute.value() => Admission::Admitted(Admitted {
                qualifier: qualifier.clone(),
                value: held.clone(),
                source: source.clone(),
                rank,
                basis: Basis::Backed,
            }),
            _ => Admission::Unbacked,
        },
    }
}

/// A projected output: one attribute per whitelisted qualifier that had something to say.
///
/// Read-only, with private fields and no public constructor. There is no default, no empty
/// projection and no accessor that invents a value for an absent attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projection {
    subject: SubjectId,
    attributes: Vec<ProjectedAttribute>,
    stripped: Vec<Qualifier>,
}

impl Projection {
    /// The identity this projection is about.
    #[must_use]
    pub const fn subject(&self) -> &SubjectId {
        &self.subject
    }

    /// The projected attributes, ordered by group and then by attribute name.
    #[must_use]
    pub fn attributes(&self) -> &[ProjectedAttribute] {
        &self.attributes
    }

    /// The entry for one attribute, when the projection carries it.
    #[must_use]
    pub fn get(&self, group: &Group, attribute: &AttributeName) -> Option<&ProjectedAttribute> {
        self.attributes
            .iter()
            .find(|entry| entry.group() == group && entry.attribute() == attribute)
    }

    /// The value projected for one attribute, when the projection carries it.
    #[must_use]
    pub fn value(&self, group: &Group, attribute: &AttributeName) -> Option<&Value> {
        self.get(group, attribute).map(ProjectedAttribute::value)
    }

    /// The whitelisted qualifiers a caller-supplied derived assertion asked for and the verified
    /// principal did not back, in sorted order.
    ///
    /// Nothing about these attributes is in the output - not the value, not the source, not the
    /// fact that a claim tried - and this list names only the qualifier, so an operator can see
    /// what was refused without the refusal having leaked a value.
    #[must_use]
    pub fn stripped(&self) -> &[Qualifier] {
        &self.stripped
    }

    /// How many attributes the projection carries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.attributes.len()
    }

    /// Whether the projection carries nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.attributes.is_empty()
    }
}

/// A whitelist and a precedence, together: what a projection may carry and who wins.
///
/// Both are declared by the caller and both are validated where they are built, so a projector
/// exists only over declarations that were accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projector {
    whitelist: Whitelist,
    precedence: Precedence,
}

impl Projector {
    /// A projector over a declared whitelist and a declared precedence.
    #[must_use]
    pub const fn new(whitelist: Whitelist, precedence: Precedence) -> Self {
        Self {
            whitelist,
            precedence,
        }
    }

    /// The whitelist this projector projects through.
    #[must_use]
    pub const fn whitelist(&self) -> &Whitelist {
        &self.whitelist
    }

    /// The precedence this projector merges under.
    #[must_use]
    pub const fn precedence(&self) -> &Precedence {
        &self.precedence
    }

    /// Project the claims of a verified identity.
    ///
    /// # Errors
    ///
    /// - [`Refusal::UnrankedSource`] when a claim's source is not ranked, refused before any seam is
    ///   called and before anything is copied;
    /// - [`Refusal::AttestationFailed`] when the principal could not be verified;
    /// - [`Refusal::ContradictoryAttestation`] when the principal states two values for one
    ///   attribute;
    /// - [`Refusal::ConflictingValues`] when one source states two values for one attribute.
    pub fn project<P: PrincipalAttestation>(
        &self,
        subject: &SubjectId,
        principal: &P,
        claims: &[Claim],
    ) -> Result<Projection, Refusal> {
        // The precedence has to be total over the sources present before anything is copied. The
        // refusal names the first unranked source in sorted order, so which refusal comes back does
        // not depend on the order the claims arrived in.
        let mut unranked: BTreeSet<&str> = BTreeSet::new();
        for claim in claims {
            if self.precedence.rank_of(claim.source()).is_none() {
                unranked.insert(claim.source().as_str());
            }
        }
        if let Some(source) = unranked.first() {
            return Err(Refusal::UnrankedSource {
                source: (*source).to_owned(),
            });
        }

        // The verified principal, read once. A failure here is a refusal and not an empty answer: a
        // projection that could not be given a subject must not read as one that found nothing.
        let held = principal
            .held_attributes(subject)
            .map_err(|problem| Refusal::AttestationFailed { problem })?;
        let attestation = Attestation::new(held)?;

        // Each claim with the rank its source carries. The check above passed, so this cannot
        // refuse; it is written as a typed failure rather than an unwrap because this crate does not
        // unwrap.
        let mut ranked: Vec<(usize, &Claim)> = Vec::with_capacity(claims.len());
        for claim in claims {
            let Some(rank) = self.precedence.rank_of(claim.source()) else {
                return Err(Refusal::UnrankedSource {
                    source: claim.source().as_str().to_owned(),
                });
            };
            ranked.push((rank, claim));
        }

        // The whitelist is the iterable, so an attribute it does not declare is never reached.
        let mut attributes: Vec<ProjectedAttribute> = Vec::new();
        let mut stripped: Vec<Qualifier> = Vec::new();
        for qualifier in self.whitelist.qualifiers() {
            let mut candidates: Vec<Admitted> = Vec::new();
            let mut unbacked = false;
            for (rank, claim) in &ranked {
                if claim.group() != qualifier.group() {
                    continue;
                }
                for attribute in claim.attributes() {
                    if attribute.name() != qualifier.attribute() {
                        continue;
                    }
                    match admit(&attestation, claim.source(), *rank, &qualifier, attribute) {
                        Admission::Admitted(admitted) => candidates.push(admitted),
                        Admission::Unbacked => unbacked = true,
                    }
                }
            }
            if candidates.is_empty() {
                if unbacked {
                    stripped.push(qualifier);
                }
                continue;
            }
            // A source that states two different values for one attribute has not decided what its
            // answer is. Precedence ranks sources, not a source against itself, so this is the one
            // tie it cannot break and the merge refuses rather than taking the one that arrived
            // first.
            //
            // Every self-conflicting source is collected and the lowest-ranked is named, a rank tie
            // going to the lexicographically smaller identifier. Returning on the first conflicting
            // pair the loop reached made the refusal depend on arrival order: two runs over the same
            // claims could name different sources for the same fault.
            let mut conflicting: Vec<(usize, &str)> = Vec::new();
            for (index, first) in candidates.iter().enumerate() {
                for second in &candidates[index + 1..] {
                    if first.source() != second.source() || first.value() == second.value() {
                        continue;
                    }
                    let source = first.source().as_str();
                    if !conflicting.iter().any(|(_, seen)| *seen == source) {
                        conflicting.push((first.rank(), source));
                    }
                }
            }
            if let Some((_, source)) = conflicting
                .iter()
                .min_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(right.1)))
            {
                return Err(Refusal::ConflictingValues {
                    qualifier: qualifier.clone(),
                    source: (*source).to_owned(),
                });
            }
            // Ranks are distinct per source, so the smallest rank is the winner. Two candidates can
            // share a rank only by coming from one source at one value, so what remains is which
            // basis to report - and that is a fixed order over the bases rather than whichever
            // candidate the iteration happened to reach first.
            if let Some(winner) = candidates
                .iter()
                .min_by_key(|candidate| (candidate.rank(), basis_order(candidate.basis)))
            {
                attributes.push(ProjectedAttribute::from_admitted(winner.clone()));
            }
        }
        Ok(Projection {
            subject: subject.clone(),
            attributes,
            stripped,
        })
    }
}

/// A fixed order over the bases, so a merge choosing between two otherwise equal candidates chooses
/// the same one whatever order they arrived in.
///
/// `Asserted` sorts before `Backed`. Both describe the same value, so the only question is which claim
/// the projection reports having made, and an asserted value is the source's own statement about the
/// attribute - it holds whether or not the attestation was consulted or succeeded. Preferring it keeps
/// the reported basis the one that does not depend on verification having run.
fn basis_order(basis: Basis) -> u8 {
    match basis {
        Basis::Asserted => 0,
        Basis::Backed => 1,
    }
}
