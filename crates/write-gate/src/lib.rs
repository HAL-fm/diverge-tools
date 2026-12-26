//! `write-gate` -- who may write which identifier family, where, under which grant, via which
//! branches, and what a write to a reviewed branch still needs.
//!
//! A write arrives as a [`WriteRequest`] and leaves as a [`Verdict`]: a [`Route`] naming the
//! bindings that permitted it, or a coded [`Refusal`]. Nothing here consults the world. The policy
//! is data an operator supplies ([`PolicyData`]), it is validated once ([`Policy::new`]), and the
//! decision is a pure function of the policy and the request.
//!
//! # The crate names nothing, the operator names everything
//!
//! The identifiers, family prefixes, branch names and paths below are the caller's words. This
//! crate carries no family name, no branch name, no organ name and no platform name of its own, and
//! it does not depend on a naming profile: a family is a prefix and a name, which is exactly the
//! pair a naming profile calls a role bound to a prefix, read here as data. That keeps the
//! dependency list empty and the vocabulary with the deployment.
//!
//! # A write needs four bindings, and every one of them must be declared
//!
//! 1. **Who** -- the principal that asks must be the principal the claimed grant was issued to.
//! 2. **Which identifier family** -- the identifier must sit under a declared family prefix
//!    ([`Refusal::UnknownFamily`]), and the grant must name that family
//!    ([`Refusal::FamilyNotGranted`]). The longest declared prefix wins, so a nested namespace root
//!    does not swallow the role beneath it. A bare prefix is a declaration, not an instance, and is
//!    refused as an unknown family.
//! 3. **Where** -- the path must sit inside one of the grant's scopes, compared segment by segment,
//!    so a scope of `src/gen` covers `src/gen/main.rs` and does not cover `src/generator.rs`.
//! 4. **Via which branch** -- the branch must match a declared branch rule
//!    ([`Refusal::UnknownBranch`]), the grant must name that rule
//!    ([`Refusal::BranchNotGranted`]), and the rule must declare the family writable through it
//!    ([`Refusal::FamilyNotWritable`]). A rule can narrow a grant and never widen it.
//!
//! # A protected branch needs its token, always
//!
//! A branch rule is [`Protection::Protected`] or [`Protection::Open`], and that is a declaration in
//! the data rather than a name in this crate. A write whose branch resolves to a protected rule is
//! permitted only when the request carries the policy's review token: absent is
//! [`Refusal::ReviewTokenMissing`], different is [`Refusal::ReviewTokenInvalid`]. There is no third
//! path to `Allowed` and no exemption -- a route to the protected branch is never permitted because
//! of what it is, only because the token the policy requires was carried.
//!
//! The token is checked last, after every other binding holds, so a valid token can never stand in
//! for a grant, a family, a path or a branch that the policy does not declare. A policy that
//! declares a protected rule and no token is refused at construction
//! ([`ConfigError::ProtectedWithoutToken`]): a protection nobody could satisfy is not a protection.
//!
//! # Fail closed
//!
//! An unknown family, an unknown branch and an unknown grant are refusals, not defaults. Nothing in
//! this crate falls back to a permissive answer, no list has a wildcard entry, and the only route to
//! a permitted write is the one place in [`Policy::evaluate`] that builds [`Verdict::Allowed`].
//!
//! # What this crate is not
//!
//! * **Not a port.** There is no reference implementation of this rule set and no test carries a
//!   source citation, because there is no source to cite.
//! * **No canonical bytes.** Nothing here is signed or hashed, so rule 3 of the track contract --
//!   vectors from a reference implementation -- has nothing to cover.
//! * **No ambient authority.** No environment, no filesystem, no socket, no process, no clock, and
//!   no panics on caller input: every way a write can fail is a [`Refusal`] with a stable code, and
//!   every way a policy can be wrong is a [`ConfigError`] with one.
//!
//! # Example
//!
//! ```
//! use write_gate::{
//!     BranchRule, Family, Grant, Policy, PolicyData, Protection, Refusal, Verdict, WriteRequest,
//! };
//!
//! let policy = Policy::new(PolicyData {
//!     families: vec![Family::new("participant", "acme:participant:")?],
//!     branches: vec![
//!         BranchRule::new("work", &["feature/*"], &["participant"], Protection::Open)?,
//!         BranchRule::new("landing", &["trunk"], &["participant"], Protection::Protected)?,
//!     ],
//!     grants: vec![Grant::new(
//!         "agent-writes",
//!         "agent-7",
//!         &["participant"],
//!         &["work", "landing"],
//!         &["records"],
//!     )?],
//!     review_token: Some("review-token".to_owned()),
//! })?;
//!
//! // A write on a work branch needs nothing beyond the grant.
//! let work = WriteRequest::new(
//!     "agent-7",
//!     "agent-writes",
//!     "acme:participant:px-1",
//!     "feature/px-1",
//!     "records/px-1.json",
//! );
//! assert!(policy.evaluate(&work).allowed());
//!
//! // The same write aimed at the protected branch is refused without the token.
//! let landing = WriteRequest::new(
//!     "agent-7",
//!     "agent-writes",
//!     "acme:participant:px-1",
//!     "trunk",
//!     "records/px-1.json",
//! );
//! assert_eq!(
//!     policy.evaluate(&landing).refusal().map(Refusal::code),
//!     Some("review_token_missing")
//! );
//! assert_eq!(
//!     policy
//!         .evaluate(&landing.clone().with_review_token("review-token"))
//!         .allowed(),
//!     true
//! );
//! # Ok::<(), write_gate::ConfigError>(())
//! ```

#![deny(missing_docs)]

pub mod branch;
pub mod error;
pub mod family;
pub mod grant;
pub mod policy;
pub mod request;
pub mod scope;
pub mod verdict;

pub use branch::{BranchPattern, BranchRule, Protection};
pub use error::ConfigError;
pub use family::Family;
pub use grant::Grant;
pub use policy::{Policy, PolicyData};
pub use request::WriteRequest;
pub use scope::Scope;
pub use verdict::{Refusal, Route, Verdict};
