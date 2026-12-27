//! A commission: authority one person delegates to one agent, and the decision over it.
//!
//! A person grants an agent the right to do named acts, inside a scope, on a lease that can be
//! revoked. The grant is a ledger row. The agent's token carries a claim naming that row, signed by a
//! key the deployment honours. This crate decides whether a presented commission holds for one act on
//! one object at one instant.
//!
//! # The row is the authority, the claim only names it
//!
//! The signature over the claim stops the naming being edited in flight. Every term that decides
//! anything - the agent, the grantor, the acts, the scope, the caps, the expiry, the revocation - is
//! read from the ledger row and never from the token. A token cannot outlive, widen or invent its
//! commission.
//!
//! # Three answers
//!
//! [`Decision::Uncommissioned`] is not a refusal: the caller carried no commission and simply acts
//! under whatever authority it already had, and the gate does not consult the ledger at all.
//! [`Decision::Refused`] means a commission was presented and does not hold, with one stable code per
//! reason. [`Decision::Accepted`] carries the row's terms. A claim that is present but unreadable is
//! a refusal, never an absence.
//!
//! # Nothing here reads the world
//!
//! There is no clock, no environment, no file, no socket, no randomness and no key material. The
//! instant is an argument, and four seams carry the side effects:
//!
//! * [`Verifier`] checks a signature over bytes with one public key. There is no signature library
//!   in this workspace, so the caller supplies one; [`KeyRing`] holds the public keys honoured
//!   during a rotation, and [`SignatureScheme`] says how a signature arrives on the wire.
//! * [`CommissionLedger`] reads a row by identifier and the rows for a lease lookup.
//! * [`UsageCounter`] counts an act's uses for one commission.
//! * [`GroupMembership`] says which membership paths a person holds.
//!
//! An unavailable ledger, counter or membership source is a refusal, never an allow.
//!
//! [`broker`] is the second, separate gate: a calling agent must hold a live subscription to the
//! group it is calling, and may call only a tool that group offers.
//!
//! # The signed bytes are not the workspace's canonical JSON
//!
//! [`Claim::signed_bytes`] reproduces the reference's serializer: sorted keys, compact separators,
//! and every non-ASCII character escaped to ASCII, with a character outside the basic plane written
//! as a surrogate pair. The workspace's `canonical-json` writes UTF-8, so it would produce different
//! bytes for exactly the claims whose text is non-ASCII and every signature over them would fail.
//! This crate therefore does not depend on it, and the escaped form is pinned as a vector.
//!
//! # Where this differs from the reference
//!
//! Each change answers a gotcha and is stated again where it lives:
//!
//! 1. An empty or unrelated scope covers nothing; only an explicit `*` covers everything
//!    ([`Scope`]).
//! 2. An empty act list grants nothing; only an explicit `*` grants every act
//!    ([`CommissionRow::actions`]).
//! 3. The agent actually acting must be the row's agent, not only the claim's ([`Gate::decide`]).
//! 4. A present but unreadable claim is [`Refusal::Unreadable`], never an absence
//!    ([`Delegation`]).
//! 5. Caps are integers per act, counted per commission, with zero meaning none
//!    ([`CommissionRow::daily_caps`]).
//! 6. A missing row is [`Refusal::Unknown`] before any scope question ([`Gate::decide`]).
//! 7. The scheme prefix is configuration, and an invalid configured key is a [`ConfigError`], not a
//!    skipped entry ([`KeyRing`]).
//! 8. Signed bytes are ASCII-escaped, as the reference wrote them ([`Claim::signed_bytes`]).
//! 9. Time is an argument, and the expiry boundary keeps the reference's asymmetry
//!    ([`CommissionRow::is_live`]).
//! 10. An unconfigured broker and an unidentified agent are refused, and non-tool methods are
//!     forwarded without the tool allowlist ([`broker`]).
//! 11. The group prefix and membership path are caller-supplied, with generic defaults
//!     ([`GroupVocabulary`]).
//!
//! # Example
//!
//! ```
//! use std::collections::BTreeMap;
//!
//! use delegated_commission::{
//!     Caller, Claim, CommissionLedger, CommissionRequest, CommissionRow, Decision, Delegation,
//!     Gate, GroupMembership, GroupVocabulary, ItemScope, KeyRing, PublicKey, Scope,
//!     SignatureScheme, Unavailable, UsageCounter, Verifier,
//! };
//!
//! struct Key(Vec<u8>);
//! impl Verifier for Key {
//!     fn verify(&self, key: &PublicKey, message: &[u8], signature: &[u8]) -> bool {
//!         key.as_bytes().as_slice() == self.0.as_slice()
//!             && !message.is_empty()
//!             && signature == b"tag"
//!     }
//! }
//!
//! struct Ledger(CommissionRow);
//! impl CommissionLedger for Ledger {
//!     fn row(&self, uid: &str) -> Result<Option<CommissionRow>, Unavailable> {
//!         Ok((self.0.uid == uid).then(|| self.0.clone()))
//!     }
//!     fn leases(&self, _: &str, _: &str, _: &str) -> Result<Vec<CommissionRow>, Unavailable> {
//!         Ok(vec![self.0.clone()])
//!     }
//! }
//!
//! struct NoUses;
//! impl UsageCounter for NoUses {
//!     fn counted(&self, _: &str, _: &str) -> Result<u64, Unavailable> {
//!         Ok(0)
//!     }
//! }
//!
//! struct NoGroups;
//! impl GroupMembership for NoGroups {
//!     fn groups_of(&self, _: &str) -> Result<Vec<String>, Unavailable> {
//!         Ok(Vec::new())
//!     }
//! }
//!
//! let row = CommissionRow {
//!     id: 1,
//!     uid: "c-001".to_owned(),
//!     actor: "agent-a".to_owned(),
//!     granted_by: "person-p".to_owned(),
//!     act: "publish".to_owned(),
//!     actions: vec!["publish_card".to_owned()],
//!     scope: Scope::from_parts(["films"], ItemScope::Nothing, Vec::<String>::new()),
//!     daily_caps: BTreeMap::new(),
//!     lease_expires_at: 1_000,
//!     revoked_at: None,
//! };
//! let key = PublicKey::from_bytes([7; 32]);
//! let ring = KeyRing::new([delegated_commission::base64::encode(key.as_bytes())])?;
//! let signer = Key(key.as_bytes().to_vec());
//! let scheme = SignatureScheme::raw();
//! let ledger = Ledger(row);
//! let no_uses = NoUses;
//! let no_groups = NoGroups;
//! let vocabulary = GroupVocabulary::default();
//! let gate = Gate::with_verifier(
//!     &ledger,
//!     &no_uses,
//!     &no_groups,
//!     &ring,
//!     &scheme,
//!     &signer,
//!     &vocabulary,
//! );
//! let claim = Claim::new("c-001", "agent-a", "person-p");
//! let delegation = Delegation::claim(claim, "dGFn");
//! let caller = Caller::agent("person-p", "agent-a");
//! let request = CommissionRequest::new("publish_card", 500);
//! assert!(gate.decide(&delegation, &caller, &request).is_accepted());
//!
//! // No commission at all is not a refusal.
//! assert!(matches!(
//!     gate.decide(&Delegation::Absent, &caller, &request),
//!     Decision::Uncommissioned
//! ));
//!
//! // An act the row does not list is refused with its code.
//! let other = CommissionRequest::new("write_review", 500);
//! assert_eq!(
//!     gate.decide(&delegation, &caller, &other).code(),
//!     Some("does_not_cover")
//! );
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![deny(missing_docs)]

pub mod base64;
pub mod broker;
pub mod claim;
pub mod decision;
pub mod keys;
pub mod row;
pub mod scope;
pub mod seams;

pub use broker::{
    Admission, BrokerConfig, BrokerGate, BrokerRefusal, GroupSubscriptions, Held, Method,
    Subscription,
};
pub use claim::{Claim, ClaimVerifier};
pub use decision::{
    Accepted, Caller, CommissionRequest, Decision, Delegation, Gate, Refusal, Term,
};
pub use keys::{ConfigError, KeyRing, PublicKey, SignatureScheme};
pub use row::{ALL_ACTS, CommissionRow, live_leases};
pub use scope::{GroupVocabulary, ItemScope, ObjectRef, Scope};
pub use seams::{CommissionLedger, GroupMembership, Unavailable, UsageCounter, Verifier};
