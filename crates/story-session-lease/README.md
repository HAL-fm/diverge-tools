# story-session-lease

The story loop's execution state machine. One story has one session, one session has at most one
owner at a time, a lease expires when the owner stops working, and a closure is never silent: it
carries a reason and emits a canonical receipt. `enqueue`, `claim`, `start`, `heartbeat`, `close`,
`redirect`, `reopen` and `tick` are the whole surface, plus the outbox the loop delivers receipts
through.

## Inputs and outputs

`LeaseEngine::new(&dyn LeaseStore, &dyn Clock, &Profile, &dyn StoryQueue, actor)` wires the machine.
`enqueue(story, agent_ref, task, payload)` returns `Enqueued { session, state, attempt, created }` and
is idempotent; `claim(story, owner, ttl_minutes)` returns `Claimed { session, token, state,
lease_expires_at, attempt }`; `start`, `heartbeat` and `close` take that `LeaseToken` and return a
`Session` (or a `Closed { session, state, closure_at, receipt }`); `tick()` returns a `Tick` with the
leases that expired, the stories requeued and the sessions reconciled against the story record.

## Refusal codes

A refused command is `Error::Refused(Refusal)`, and `Refusal::code` is the stable handle: route on the
code, log `Display` beside it. Codes are `snake_case` of the variant and are never renamed.

| code | variant | wire text | meaning |
|---|---|---|---|
| `missing_session` | `MissingSession` | `missing session` | no session for that story |
| `not_claimable` | `NotClaimable` | `not claimable (state ..)` | the session exists but is not `pending` |
| `not_claimed` | `NotClaimed` | `not claimed (state ..)` | `start` needs a claimed session |
| `not_working` | `NotWorking` | `not working (state ..)` | `heartbeat` needs a session holding a lease |
| `not_terminal_state` | `NotTerminalState` | `'..' is not a terminal state` | the requested state does not end a turn |
| `closure_requires_reason` | `ClosureRequiresReason` | `a closure requires a reason` | a closure with no reason |
| `already_closed` | `AlreadyClosed` | `already closed (state ..)` | the session already ended |
| `redirect_requires_guidance` | `RedirectRequiresGuidance` | `a redirect requires guidance` | a redirect with nothing to act on |
| `no_turn_to_redirect` | `NoTurnToRedirect` | `no turn to redirect (state ..)` | nothing has been done yet |
| `closed_for_target` | `ClosedForTarget` | `session closed for ..` | closed somewhere other than review, so it cannot be reopened |
| `lease_lost` | `LeaseLost` | `the lease is held by ..` | another owner holds it, or it was reclaimed at a later attempt |
| `lease_expired` | `LeaseExpired` | `the lease expired at ..` | the lease lapsed before the owner acted |
| `lease_required` | `LeaseRequired` | `a .. session may only be closed by its owner` | a leased session closed without its token |
| `write_conflict` | `WriteConflict` | `the row moved: expected ..` | the row changed between the read and the write |
| `missing_outbox` | `MissingOutbox` | `no outbox row for '..'` | `outbox_mark` for a key that is not there |

`Error` also carries `Store`, `Profile` (the profile cannot mint what the crate needs) and `Receipt`
(a receipt could not be canonicalised).

## Seams the caller supplies

`LeaseStore` is every read and write, and `claim_pending` is specified as atomic and conditional on
the row still being pending - a store that gets that wrong cannot be repaired above the seam.
`MemoryStore` is the single-process default and `SqliteStore` is the one that survives a restart.
`Clock` supplies the single instant per operation; `ManualClock` lets a test own it. `StoryQueue`
takes the story-record writes a sweep would otherwise make, with `NullQueue` for the deployment where
the loop owns no story record. The `Profile` mints session identifiers under its `procedure` role, so
a profile without that role refuses to mint rather than inventing a prefix.

## Example

```rust
use naming_profile::Profile;
use story_session_lease::{
    CloseRequest, LeaseEngine, ManualClock, MemoryStore, NullQueue, SessionState, Timestamp,
};

fn main() -> Result<(), story_session_lease::Error> {
    let store = MemoryStore::new();
    let clock = ManualClock::at(Timestamp::from_seconds(1_767_225_600));
    let profile = Profile::default_profile();
    let engine = LeaseEngine::new(&store, &clock, &profile, &NullQueue, "diverge:participant:ana");

    // Enqueueing the same story twice yields one session.
    let first = engine.enqueue("story-a", "worker/loop@abc123", "task-1", "probe")?;
    assert!(first.created);
    assert_eq!(first.state, SessionState::Pending);
    assert!(!engine.enqueue("story-a", "worker/loop@abc123", "task-1", "probe")?.created);

    // The claim is the fence: only its token may start, extend or close the turn.
    let claimed = engine.claim("story-a", "worker-1", 30)?;
    assert_eq!(claimed.attempt, 1);
    let running = engine.start("story-a", &claimed.token, "picked up")?;
    assert_eq!(running.state, SessionState::Running);

    // A closure needs a reason and emits a canonical receipt.
    let closed = engine.close(&CloseRequest {
        story_id: "story-a",
        state: "done",
        reason: "work landed",
        external_ref: "",
        target: "",
        note: "",
        token: Some(&claimed.token),
    })?;
    assert_eq!(closed.state, SessionState::Done);
    assert!(!closed.receipt.is_empty());
    Ok(())
}
```
