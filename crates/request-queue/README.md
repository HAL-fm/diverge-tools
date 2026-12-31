# request-queue

A pending-request queue with attributed answers, and the gates on speaking. One process owns the
account a request stream is delivered to, so requests are pulled rather than pushed: a relay appends
each arrival to a queue, a client lists what is waiting, and a human client answers one by id. The
answer is attributed to the client and the subject that gave it, and the request leaves the queue.
Posting into the one room the deployment allows is gated the same way, with a bound on the text and a
sliding-minute limit. Every operation is a pure transition: it takes the current state and returns
the next one plus what it recorded or planned, or a typed refusal.

## Inputs and outputs

- `Policy::standard()` or `Policy::from_spec(PolicySpec) -> Result<Policy, Refusal>`: the answer
  clients, the send clients, the one room, the send limit, the queue cap, the text bound, the relayed
  cap and the text that stands for "never expires".
- `Caller::verified(Actor::new(client, subject))`, `Caller::unverified(...)`, `Caller::anonymous()`.
  `caller.answerer(&Policy) -> Result<Answerer, Refusal>` and `caller.speaker(&Policy) ->
  Result<Speaker, Refusal>` are the only way to reach the two acts that write.
- `listing(&State, at: Instant) -> Listing` answers `pending()`, `expired()`, `count()` and
  `stored()`, oldest first.
- `answer(&State, &Answerer, &RequestId, text, at) -> Result<Transition, Refusal>` removes the
  request and appends an `Answered` record naming the client and subject.
- `send(&State, &Speaker, &Policy, SendRequest::new(room, text), at) -> Result<Transition, Refusal>`;
  the outcome is `Outcome::Sent(SendPlan)`, whose `room()` and `text()` are what to post.
- `enqueue(&State, &RequestFrame, &Policy) -> Result<Transition, Refusal>`, with the requests the cap
  dropped returned in `Outcome::Queued::dropped`; `withdraw(&State, &RequestId) -> Result<Transition,
  Refusal>`.
- `forward(&State, &Policy) -> RelayPlan`, whose `frames()`, `records()` and `commit(&State,
  written)` turn a write that actually happened into the next state.
- `State::from_parts(pending, answered, relayed, sends) -> Result<State, Refusal>` and
  `State::from_snapshot(&Value) -> Result<State, Refusal>`; `Transition::state()` and
  `into_state()` are the next state.

## Refusal codes

`Refusal::code()` - the stable reason codes. Nothing here is answered with a boolean.

| code | means |
|---|---|
| `actor_unverified` | The caller presented claims that nothing verified. |
| `actor_anonymous` | No caller is attached to the operation at all. |
| `client_unnamed` | The verified claims name no client. |
| `client_not_answer_client` | A verified client the answer policy does not name. |
| `client_not_send_client` | A verified client the send policy does not name. |
| `claims_not_object` | A claims value was not an object. |
| `claim_not_text` | A claim this crate reads was not text. |
| `client_id_blank` | A policy's client list named a blank client. |
| `send_limit_zero` | The send limit is zero. |
| `queue_cap_zero` | The queue cap is zero. |
| `max_text_zero` | The maximum text length is zero. |
| `relayed_cap_zero` | The relayed-list cap is zero. |
| `no_room_configured` | The policy names no room. |
| `room_not_allowlisted` | A requested room is not the one the policy names. |
| `request_id_missing` | A request arrived without a non-empty id. |
| `request_id_not_text` | A request id was present but was not text. |
| `request_id_pending` | A request with this id is already pending. |
| `request_id_answered` | A request with this id has already been answered. |
| `no_pending_request` | No pending request carries this id. |
| `request_expired` | The request is past its expiry, so it is no longer offered. |
| `answer_empty` | An answer was empty. |
| `answer_not_text` | A stored answered record held something other than text. |
| `text_required` | The text to send was empty or only whitespace. |
| `text_too_long` | The text to send is longer than the policy allows. |
| `rate_limited` | The send log already holds the limit in the last minute. |
| `queue_not_list` | A pending snapshot was not a list. |
| `queue_entry_not_object` | A pending entry is not an object. |
| `queue_duplicate_id` | A pending snapshot repeats an id. |
| `field_not_text` | A field of a snapshot entry was present but not text. |
| `expiry_unparsed` | A request's expiry text is not one this crate can read. |
| `answered_not_list` | An answered snapshot was not a list. |
| `answered_entry_not_object` | An answered entry is not an object. |
| `relayed_not_list` | A relayed snapshot was not a list. |
| `relayed_entry_not_object` | A relayed entry is not an object. |
| `frame_not_object` | A frame was not an object. |
| `request_not_object` | A frame's `request` value was not an object. |
| `withdrawn_not_object` | A frame's `withdrawn` value was not an object. |
| `frame_field_not_object` | A frame's nested field was present but not an object. |
| `frame_field_not_text` | A frame's nested field was present but not text. |
| `withdrawn_id_not_text` | A withdrawal's id was present but was not text. |
| `written_beyond_plan` | A relay pass reported writing more frames than the plan holds. |
| `send_log_unordered` | The supplied send log is not ordered oldest first. |
| `instant_out_of_range` | An instant did not fit the representable range. |

## Seams the caller supplies

- Verification - claims arrive as a `ClaimSet` a verifier has already read, and the caller states its
  verdict with `Verification`. This crate does not decode a token; only a verified caller can become
  an `Answerer` or a `Speaker`.
- The state - `State` is a value, decoded from a snapshot or built from typed parts. Concurrency is
  the caller's: the crate is a pure transition, so a lock or a transaction belongs outside it.
- The instant - every operation that judges time takes an `Instant`, and the send log lives inside
  the state, so the same state and the same instant give the same answer.
- The transport - `send` returns a `SendPlan`, and `forward` returns a `RelayPlan` a caller executes
  frame by frame and then commits with the count it actually wrote.
- `Policy` - the room, the client lists and every limit, as data. There is no clock, file, socket,
  environment or runtime dependency in the crate.

## Example

The block is the crate's own doctest, reproduced verbatim: the lines beginning with `#` are
rustdoc's hidden wrapper, so the whole block runs as written under `cargo test --doc`.

```rust
use request_queue::{
    Actor, Caller, Expiry, Instant, Policy, Request, RequestId, State, answer, listing,
};

# fn main() -> Result<(), request_queue::Refusal> {
let policy = Policy::standard();
let id = RequestId::new("r1")?;
let state = State::from_parts(
    vec![Request::new(id.clone(), "operator", "what now?", Expiry::Never)],
    Vec::new(),
    Vec::new(),
    Vec::new(),
)?;
let at = Instant::from_secs(1_800_000_000);

assert_eq!(listing(&state, at).count(), 1);

let caller = Caller::verified(Actor::new("diverge:client:human", "operator"));
let answerer = caller.answerer(&policy)?;
let turn = answer(&state, &answerer, &id, "this", at)?;
assert!(turn.state().pending().is_empty());
assert_eq!(turn.state().answered().len(), 1);
assert_eq!(turn.state().answered().first().map(|done| done.answered_by()), Some("diverge:client:human"));
# Ok(())
# }
```
