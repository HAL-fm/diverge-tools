# participation-record

One participant, one canonical identifier, many platform claims, and the events that say what it did.
In a federation of platforms nobody owns identity: a chat service knows a handle, a forge knows a
login, a mail system knows an address, and each of them will call its own name for a person the name.
The participant is the thing that persists across them, so this crate keeps two records and one rule
between them. A participant is a bounded record with a canonical identifier, a kind, a lifecycle
status, a mutable label, its grants and the identity claims other platforms make about it. An
event attributes circumstance, evidence and criteria to a participant by reference, and describes no
identity of its own. The rule the ledger enforces: a claim belongs to exactly one participant, and one
participant has exactly one canonical identifier.

## Inputs and outputs

- `Rules::new(Profile, Contract) -> Result<Rules, Error>` holds the naming profile and the schema
  tags. `mint(role, slug)` builds an identifier and checks it; `check(role, token)` checks one
  somebody else minted; `criterion`, `evidence` and `prefix` are the same question for the other
  reference kinds.
- `Participant::new(&Rules, slug, Kind, name) -> Result<Participant, Error>` mints the identifier;
  `with_id` takes an existing one. `Kind` is `Human`, `Agent`, `Process`, `Plant`, `Animal` or
  `Place`; `Status` is the lifecycle. Builders: `with_claim`, `with_status`, `with_sponsor`,
  `with_placement`, `with_grant`. `validate(&Rules)` checks the record alone.
- `ParticipationEvent::new(&Rules, slug, participant, event_type, occurred_at, placement, outcome)`
  with `with_role`, `with_step`, `with_requester`, `with_reviewer`, `with_description`,
  `with_uncertainty`, `with_evidence`, `with_criterion`, `with_related`, `with_aim`, `with_producer`
  and `with_receipt`. `validate(&Rules)` checks the shape; referential integrity is the ledger's job.
- `Ledger::new()`, `insert_participant(&Rules, Participant)`, `replace_participant`,
  `append_event(&Rules, ParticipationEvent)`, plus `participant(id)`, `participants()`, `event(id)`,
  `events()`, `events_of(participant)` and `claimant(platform, identifier)`.
- `Records::new(Rules, S)` wraps any `RecordStore` with the same operations over a store, refusing a
  lost write as `Error::Conflict`. `MemoryStore` is the in-memory default with the same
  compare-and-swap a durable store owes.

## Refusal codes

`Error::code()` - one code per way a record, a reference or a write is refused.

| code | means |
|---|---|
| `missing_field` | A required field was absent, empty or whitespace. |
| `schema_violation` | The record does not conform to the contract's shape. |
| `invalid_timestamp` | A timestamp is not RFC 3339, or names an instant that does not exist. |
| `invalid_identifier` | A token is not an identifier of the role it was used as. |
| `invalid_evidence` | A reference is not a content address. |
| `invalid_criterion` | A criterion reference is not a versioned criterion identifier. |
| `undeclared_role` | A role the record cites is not declared by the naming profile. |
| `unknown_kind` | The participant's kind is not in the contract's enum. |
| `unknown_status` | The participant's status is not in the contract's enum. |
| `duplicate_participant` | The ledger already holds a participant under this identifier. |
| `duplicate_event` | The ledger already holds an event under this identifier; events are append-only. |
| `duplicate_claim` | One participant lists the same platform identifier twice. |
| `conflicting_claim` | Two participants claim one platform identifier, or a claim is another participant's identifier. |
| `unknown_participant` | An event cites a participant the ledger does not hold. |
| `unknown_event` | An event cites another event the ledger does not hold. |
| `store_failure` | The store could not be read or written. |
| `store_conflict` | Another writer landed first, so this write was not applied. |

## Seams the caller supplies

- `Profile` - every identifier is classified by the naming profile's registry, so no estate vocabulary
  is compiled in. A role the profile does not declare is a refusal, not an unchecked field.
- `Contract` - the participant and event schema tags and the evidence rule, as data.
- `RecordStore` - `load()` answers the records and the `StoreRevision` they were read at; `save(...,
  expected)` is conditional and returns `Ok(false)` without writing when the store has moved. A caller
  carries the revision it loaded, so a race produces one winner and one refusal instead of a silent
  overwrite.
- The instant - every timestamp is a parameter, checked for shape. There is no clock, no environment,
  no socket and no filesystem in the crate.

## Example

```rust
use naming_profile::Profile;
use participation_record::{
    Contract, IdentityClaim, Kind, Ledger, Participant, ParticipationEvent, Rules,
};

let rules = Rules::new(Profile::default_profile(), Contract::default()).expect("rules");
let mut ledger = Ledger::new();

let participant =
    Participant::new(&rules, "px-1", Kind::Agent, "the first agent").expect("a participant");
let participant_id = participant.id.clone();
assert!(participant_id.starts_with("diverge:participant:"));
ledger
    .insert_participant(&rules, participant)
    .expect("an identifier nothing holds");

// An event attributes circumstance to the participant, by reference.
let event = ParticipationEvent::new(
    &rules,
    "ev-1",
    &participant_id,
    "reviewed",
    "2026-01-02T03:04:05Z",
    "diverge:subject.placement:site-a",
    "ok",
)
.expect("an event");
ledger.append_event(&rules, event).expect("an appended event");
assert_eq!(ledger.events_of(&participant_id).len(), 1);

// One platform identifier belongs to exactly one participant.
let mut first = Participant::new(&rules, "px-2", Kind::Human, "one").expect("a participant");
first
    .claims
    .push(IdentityClaim::new("chat", "handle-1").expect("a claim"));
ledger.insert_participant(&rules, first).expect("a first claim");

let mut second = Participant::new(&rules, "px-3", Kind::Human, "two").expect("a participant");
second
    .claims
    .push(IdentityClaim::new("chat", "handle-1").expect("a claim"));
let refused = ledger
    .insert_participant(&rules, second)
    .expect_err("a claim already held");
assert_eq!(refused.code(), "conflicting_claim");
```
