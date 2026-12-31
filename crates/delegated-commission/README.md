# delegated-commission

A person's authority delegated to one agent, and the decision over it. The grant is a ledger row; the
agent's token carries a claim naming that row, signed by a key the deployment honours. The signature
stops the naming being edited in flight, and every term that decides anything - the agent, the
grantor, the acts, the scope, the caps, the lease, the revocation - is read from the row rather than
from the token, so a token cannot outlive, widen or invent its commission. A caller that presents no
claim is not refused: it simply is not acting under a commission, which is a different answer from
one that was presented and does not hold.

## Inputs and outputs

- `Gate::new(&dyn CommissionLedger, &dyn UsageCounter, &dyn GroupMembership, ClaimVerifier,
  &GroupVocabulary)`, or `Gate::with_verifier(...)` for the common case: the same three seams plus a
  `&KeyRing`, a `&SignatureScheme` and a `&dyn Verifier`.
- `Gate::decide(&Delegation, &Caller, &CommissionRequest) -> Decision`. `Delegation` is `Absent`,
  `Unreadable` or `Claim { claim, signature }` (`Delegation::claim(claim, signature)`); `Caller` is
  `person(handle)` or `agent(handle, actor)`; `CommissionRequest::new(action, now)` with an optional
  `.on(ObjectRef)`.
- `Decision::Uncommissioned`, `Decision::Refused(Refusal)` or `Decision::Accepted(Accepted)`, with
  `label()`, `is_accepted()`, `is_refused()`, `is_uncommissioned()`, `code()` and `refusal()`.
  `Accepted` carries the row's terms: acts, scope, caps, expiry.
- `CommissionRow` is the authority: `uid`, `actor`, `granted_by`, `act`, `actions`, `scope`,
  `daily_caps`, `lease_expires_at`, `revoked_at`. `live_leases` and `newest_lease` answer the lease
  lookup from rows the ledger returned.
- `Claim::new(uid, actor, on_behalf_of)` with `with_actions`, and `Claim::signed_bytes() -> String`
  for the bytes a signature covers. `ClaimVerifier::verify(&Claim, &str) -> bool` checks one against
  a `KeyRing`.
- `BrokerGate::admit(...) -> Result<Admission, BrokerRefusal>` is the second, separate gate: a
  calling agent must hold a live subscription to the group it calls, and a tool call must name a tool
  that group offers. `Admission` is `ListTools`, `CallTool` or `Forwarded`.
- `base64::encode` and `base64::decode` are here because a key and a signature arrive as text and the
  decoder is strict: standard alphabet, padding required, unused trailing bits zero.

## Refusal codes

`Refusal::code()` - the decision ladder, in the order it runs. An earlier step always wins.

| code | means |
|---|---|
| `unreadable` | A commission field was present but could not be read, or named no commission. |
| `unsigned` | The signature does not cover the claim under any honoured key. |
| `unknown` | The ledger has no row for the identifier the claim names. |
| `revoked` | The commission was revoked; revocation wins over expiry. |
| `expired` | The lease expired at or before the caller's instant. |
| `mismatch` | A row term disagrees with the claim, or the caller is not the agent the row names. |
| `not_yours` | The commission was granted by somebody other than the calling person. |
| `does_not_cover` | The row's act list does not cover the act. An empty list covers nothing. |
| `daily_cap` | The act's cap, counted per commission, has been reached. Zero admits nothing. |
| `scope_does_not_cover` | The row's scope does not reach the object. |
| `ledger_unavailable` | The ledger could not be read. |
| `usage_unavailable` | The usage counter could not be read. |
| `membership_unavailable` | Group membership could not be read. |

`BrokerRefusal::code()` - the broker gate.

| code | means |
|---|---|
| `not_configured` | The broker has no group configured. |
| `unidentified_agent` | The caller's agent identity is empty. |
| `subscriptions_unavailable` | The subscription source could not be read. |
| `no_live_subscription` | The agent holds no live subscription to this group. |
| `tool_not_offered` | The tool is not one the group offers. |

`ConfigError` has no string code; it is a construction refusal, returned by `KeyRing::new`,
`SignatureScheme` and `GroupVocabulary` before any decision is made: `KeyEncoding`, `KeyLength`,
`SignaturePrefixEmpty`, `GroupPrefixEmpty`.

## Seams the caller supplies

- `Verifier` - checks a signature over bytes with one public key. There is no signature library in
  this workspace, so the caller supplies one.
- `CommissionLedger` - a row by identifier, and the rows a lease lookup needs. `leases` receives the
  actor, grantor and act.
- `UsageCounter` - how many times an act has been counted for one commission.
- `GroupMembership` - the membership paths a person holds.
- `KeyRing` and `SignatureScheme` - the honoured public keys, including both keys during a rotation,
  and how a signature arrives on the wire.
- `GroupVocabulary` - the group prefix and membership path, with generic defaults.
- The instant - every call takes `now`, and the lease boundary is the reference's: expired in
  enforcement, live in the lookup.

No clock, environment, file, socket, randomness or key material is read here.

## Example

The block is the crate's own doctest, reproduced verbatim: the lines beginning with `#` are
rustdoc's hidden wrapper, so the whole block runs as written under `cargo test --doc`.

```rust
use std::collections::BTreeMap;

use delegated_commission::{
    Caller, Claim, CommissionLedger, CommissionRequest, CommissionRow, Decision, Delegation,
    Gate, GroupMembership, GroupVocabulary, ItemScope, KeyRing, PublicKey, Scope,
    SignatureScheme, Unavailable, UsageCounter, Verifier,
};

struct Key(Vec<u8>);
impl Verifier for Key {
    fn verify(&self, key: &PublicKey, message: &[u8], signature: &[u8]) -> bool {
        key.as_bytes().as_slice() == self.0.as_slice()
            && !message.is_empty()
            && signature == b"tag"
    }
}

struct Ledger(CommissionRow);
impl CommissionLedger for Ledger {
    fn row(&self, uid: &str) -> Result<Option<CommissionRow>, Unavailable> {
        Ok((self.0.uid == uid).then(|| self.0.clone()))
    }
    fn leases(&self, _: &str, _: &str, _: &str) -> Result<Vec<CommissionRow>, Unavailable> {
        Ok(vec![self.0.clone()])
    }
}

struct NoUses;
impl UsageCounter for NoUses {
    fn counted(&self, _: &str, _: &str) -> Result<u64, Unavailable> {
        Ok(0)
    }
}

struct NoGroups;
impl GroupMembership for NoGroups {
    fn groups_of(&self, _: &str) -> Result<Vec<String>, Unavailable> {
        Ok(Vec::new())
    }
}

let row = CommissionRow {
    id: 1,
    uid: "c-001".to_owned(),
    actor: "agent-a".to_owned(),
    granted_by: "person-p".to_owned(),
    act: "publish".to_owned(),
    actions: vec!["publish_card".to_owned()],
    scope: Scope::from_parts(["films"], ItemScope::Nothing, Vec::<String>::new()),
    daily_caps: BTreeMap::new(),
    lease_expires_at: 1_000,
    revoked_at: None,
};
let key = PublicKey::from_bytes([7; 32]);
let ring = KeyRing::new([delegated_commission::base64::encode(key.as_bytes())])?;
let signer = Key(key.as_bytes().to_vec());
let scheme = SignatureScheme::raw();
let ledger = Ledger(row);
let no_uses = NoUses;
let no_groups = NoGroups;
let vocabulary = GroupVocabulary::default();
let gate = Gate::with_verifier(
    &ledger,
    &no_uses,
    &no_groups,
    &ring,
    &scheme,
    &signer,
    &vocabulary,
);
let claim = Claim::new("c-001", "agent-a", "person-p");
let delegation = Delegation::claim(claim, "dGFn");
let caller = Caller::agent("person-p", "agent-a");
let request = CommissionRequest::new("publish_card", 500);
assert!(gate.decide(&delegation, &caller, &request).is_accepted());

// No commission at all is not a refusal.
assert!(matches!(
    gate.decide(&Delegation::Absent, &caller, &request),
    Decision::Uncommissioned
));

// An act the row does not list is refused with its code.
let other = CommissionRequest::new("write_review", 500);
assert_eq!(
    gate.decide(&delegation, &caller, &other).code(),
    Some("does_not_cover")
);
# Ok::<(), Box<dyn std::error::Error>>(())
```
