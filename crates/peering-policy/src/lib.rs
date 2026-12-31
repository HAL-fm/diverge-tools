//! A cross-network peering decision, answered ALLOW or refused with a code.
//!
//! A [`Request`] names a source network, a target network, the realm that owns the source, the
//! deployment tier the source runs in, and whether the caller is offering a cross-tier override. A
//! [`Guard`] holds an allow matrix and answers with a [`Verdict`]: [`Verdict::Allow`] carries the
//! [`Match`] that admitted the pair, and [`Verdict::Deny`] carries a [`Refusal`] with a stable
//! [`code`](Refusal::code).
//!
//! # The rules, in the order they run
//!
//! 1. **Names.** A blank source or target network is refused ([`Refusal::InvalidNetwork`]). Nothing
//!    downstream can be decided about a name that is not there.
//! 2. **Self-peering.** A network may not peer with itself ([`Refusal::SelfPeering`]). Identity is the
//!    exact string: `net-a` and `NET-A` are two networks, as they are to every other lookup in this
//!    crate.
//! 3. **The allow matrix.** The matrix is keyed by source network *or* by tenant realm. For one
//!    request both keys are read, the two target lists are unioned, and the target is admitted when it
//!    appears in that union or when the union carries the wildcard `"*"`
//!    ([`AllowMatrix::permits`]). A target the union does not name is refused
//!    ([`Refusal::TargetNotAllowed`]) and the refusal carries the union, so an operator sees what the
//!    config actually authorized.
//! 4. **Tier isolation.** A production source may not peer with a non-production target unless the
//!    request carries [`Request::allowing_cross_tier`] ([`Refusal::CrossTierBlocked`]). This runs after
//!    the matrix and independently of it: a matrix entry naming a development target does not make the
//!    pair legal. The source tier is read from the request's environment string; the target tier is
//!    read from the target network's name.
//!
//! # What an unknown tier and an unknown network mean
//!
//! Neither is the permissive one.
//!
//! - An **unknown source tier** - no environment supplied, a blank one, or a string that is neither a
//!   production word nor a listed non-production word - is [refused](Refusal::UnknownSourceTier). It is
//!   not defaulted to production and it is not read as non-production.
//! - An **unknown target tier** is [refused](Refusal::UnknownTargetTier) when a production source asks.
//!   A non-production source makes no tier claim, so its target's tier is not a decision input and is
//!   not consulted; the matrix is then the only gate.
//! - An **unknown network** is a target that neither the source's key, nor the realm's key, nor a
//!   wildcard entry names. It is [refused](Refusal::TargetNotAllowed). A source with no key at all
//!   reaches the same refusal: its side of the union is empty. An unknown realm is the same again -
//!   its key contributes nothing.
//! - There is no "no matrix" state to fall into. [`Guard::new`] refuses an empty matrix
//!   ([`Refusal::EmptyAllowMatrix`]), so a guard that permits everything cannot be built in the first
//!   place.
//!
//! # Where this is stricter than the reference
//!
//! The ported decision is the reference's, except for the places below. Every one of them is an
//! inherited default or missing-configuration path that returned the permissive verdict. Each is a
//! refusal here, tested against the reference's own answer wherever the input can be expressed on
//! both sides (`tests/vectors.rs`), so the divergence is a decision on the record rather than an
//! accident. `// ported:` comments name the source tests the approved paths come from.
//!
//! 1. **An empty allow matrix meant "allow everything".** The reference checked the matrix only when it
//!    was truthy, so `{}` - the default, and what a deployment with no peering config runs with -
//!    skipped the check entirely. Here an empty matrix has no guard at all: [`Guard::new`] refuses it.
//! 2. **A missing environment defaulted to production.** The reference invented a tier when none was
//!    supplied. This crate refuses instead: an unstated tier is not evidence about the tier, and the
//!    isolation rule must not run on a fact nobody asserted. (It happened to be the restrictive guess,
//!    but it is still a guess, and a dev tenant that forgot its metadata was silently treated as
//!    production.)
//! 3. **An unrecognised environment fell through as non-production.** `"staging"`, `""`, and `None`
//!    (via `str(None) == "none"`) all missed the production substring test and therefore skipped
//!    isolation: a production tenant with a typo in its tier metadata could reach anything. Refused
//!    here.
//! 4. **An unrecognised target name was treated as the same tier.** A production source could peer
//!    with any target whose name carried no development word. A production source now needs a target
//!    whose tier it can prove; `net-partner-01` is refused from production and admitted from
//!    non-production.
//! 5. **The cross-tier override was read for truthiness.** In the reference the string `"false"` is
//!    truthy, so a JSON config or form field carrying `"false"` granted the override it was meant to
//!    withhold. The override is a `bool` here and a string cannot reach it.
//! 6. **Tier and metadata values were coerced with `str()`.** A number, a null or a nested object
//!    became a tier string instead of a configuration error. [`Request::in_environment`] takes text; a
//!    caller with a non-text value has to decide what it means.
//! 7. **Blank network names were matched literally.** `""` self-peered with `""`, and a blank matrix
//!    entry could authorize a blank target. Both are [`Refusal::InvalidNetwork`] or
//!    [`Refusal::InvalidAllowMatrix`] here, before any decision is taken.
//! 8. **The matrix's shape was whatever Python accepted.** A string value was iterated into
//!    one-character targets by `set.update`. [`AllowMatrix`] holds target lists and refuses blank keys
//!    and blank targets at insertion.
//! 9. **The reference's global `strict_environment_isolation = False` switch is not ported.** The tier
//!    rule is unconditional; the only relaxation is the explicit per-request
//!    [`Request::allowing_cross_tier`], which is visible in the request that used it. A global off
//!    switch is how a guard gets disabled during an incident and stays disabled.
//!
//! # What it keeps, quirks included
//!
//! - Tiers are matched by substring, not by membership in a closed set: an environment containing
//!   `prod` is production (`"preproduction"` and `"prod-eu"` both are), and a target name containing a
//!   non-production word is non-production. For a target, the non-production words are checked first,
//!   so `net-prod-dev` is non-production - the restrictive reading, and the reference's. For a source,
//!   `prod` is checked first, also the reference's.
//! - The matrix is consulted before the tier rule. A production source asking for an unauthorized
//!   development target is refused for the matrix, not for the tier; both are refusals, and the code
//!   says which rule fired.
//! - `"*"` is a wildcard as a *target value* only. A `"*"` key is a literal key that matches a source
//!   named `"*"` and nothing else - the reference's semantics, kept as they were.
//! - The realm key is additive. A request that matches the source's key, the realm's key or both is
//!   admitted, and the [`Match`] reports which.
//! - The request is the whole input. There is no clock, no environment lookup, no file and no socket in
//!   this crate, and construction touches nothing outside its arguments.
//!
//! # Not ported, because it decided nothing
//!
//! The reference's policy object also carried `max_peers_per_network` and `disallowed_cidrs`, and the
//! hook object carried `priority`, `failure_policy` and an `evaluated_rules` audit list. None of them
//! is read by the peering decision; they are plumbing around it, and a capacity count or a CIDR check
//! needs state this crate deliberately does not hold. A caller that wants them composes them around
//! [`Guard::check`].
//!
//! # Example
//!
//! ```rust
//! use peering_policy::{AllowMatrix, Guard, Match, Request};
//!
//! let guard = Guard::from_pairs([
//!     ("net-prod-a", vec!["net-prod-b", "net-dev"]),
//!     ("tenant-example", vec!["net-prod-c"]),
//! ])
//! .expect("a guard with an entry in it");
//!
//! let allowed = guard.check(
//!     &Request::new("net-prod-a", "net-prod-b")
//!         .for_realm("tenant-example")
//!         .in_environment("production"),
//! );
//! assert!(allowed.is_allowed());
//! assert_eq!(allowed.code(), "allow");
//! assert_eq!(allowed.allowance().expect("an allowance").matched(), Match::Network);
//!
//! // The allowlist admits the pair; tier isolation still refuses it.
//! let cross_tier = guard.check(&Request::new("net-prod-a", "net-dev").in_environment("production"));
//! assert_eq!(cross_tier.code(), "cross_tier_blocked");
//!
//! // The override is a bool on the request, and it relaxes nothing else.
//! let overridden = guard.check(
//!     &Request::new("net-prod-a", "net-dev")
//!         .in_environment("production")
//!         .allowing_cross_tier(),
//! );
//! assert!(overridden.is_allowed());
//!
//! // There is no "no allowlist" state to fall into.
//! let empty = Guard::new(AllowMatrix::new()).expect_err("an empty allowlist is not a guard");
//! assert_eq!(empty.code(), "empty_allow_matrix");
//! ```

#![deny(missing_docs)]

mod guard;
mod matrix;
mod refusal;
mod tier;

pub use guard::{Allowance, Guard, Request, Verdict};
pub use matrix::{AllowMatrix, Match, WILDCARD};
pub use refusal::{Network, Refusal};
pub use tier::Tier;
