# stream-session-ledger

One stream session's lifecycle, as a state machine with no side effects. A session is an
agent's stream, from the moment someone asks for it to the moment it stops answering. This
crate is the record of that life and the handful of rules that move it: nothing about
endpoints, media registration, archive writes, notifications, clocks or threads is here.

## Inputs and outputs

`Ledger` holds the sessions and every operation takes `&self`, returning a new ledger beside
the session and the effects:

- `start(&StartRequest, now) -> Result<Outcome, Error>` puts a session in `Provisioned` with
  the supplied instant as both creation time and last heartbeat.
- `heartbeat(&str, &Telemetry, now) -> Result<Outcome, Error>` moves it to `Live`, or to
  `Degraded` when the frame rate is below `MIN_FPS` or the dropped-frame count above
  `MAX_DROPPED_FRAMES`.
- `end(&str, recording_uri) -> Result<Outcome, Error>` closes it and records the location the
  caller named. Ending a closed session again is allowed and replaces that location; ending an
  expired one closes it.
- `sweep(now, Ttl) -> Result<Swept, Error>` expires every session whose last heartbeat is
  older than the span. Terminal states are untouched, and the test is strictly older, so a
  session exactly at its span is left alone.
- `get(&str)`, `list(tenant)`, `len()`, `is_empty()`: sessions come back as copies, so a caller
  cannot move a stored status without a transition.

`Outcome` and `Swept` each carry `effects`, a `Vec<Effect>` in a fixed order per transition: a
start is provision then announce, an end is archive, revoke then alert, and a sweep emits
revoke then alert per expired session in session-identifier order.

## Refusal codes

| code | means |
|---|---|
| `tenant_and_agent_required` | a start with an empty tenant or agent |
| `session_id_required` | a start with no session id; this crate mints none |
| `duplicate_session` | a start whose identifier is already in the ledger |
| `session_not_found` | a call about a session this ledger does not hold |
| `session_already_ended` | a heartbeat on a session that already ended; the status is carried |
| `fps_not_finite` | the frame rate is a NaN or an infinity |
| `duration_not_finite` | the duration is a NaN or an infinity |
| `dropped_frames_negative` | the dropped-frame count is below zero |
| `ttl_not_positive` | a sweep with a span of no time at all |

## Seams the caller supplies

- The clock: every operation takes the instant of the call as an `Instant`, so a lifecycle
  replays at the instant it was recorded.
- The identifier generator: the session id is required on the start request and is never
  minted from a clock.
- The effect executor: provisioning, announcing, archiving, revoking and alerting are all
  values in a list. Delivering an effect, retrying it, recording it or refusing it is the
  caller's, and a failure is the caller's to see.
- The sweep's timer: `sweep` takes the instant; a ticker belongs to the caller. `Ttl::DEFAULT`
  is thirty seconds for a caller that wants that policy.

The ledger is a value with no lock, cell or global, so an operation is a function of the
ledger, the request and the instant, and the caller decides where the authoritative set lives.

## Example

This is the crate's doctest, so it runs under `cargo test -p stream-session-ledger --doc`.

```rust
use stream_session_ledger::{Instant, Ledger, SessionStatus, StartRequest, Telemetry, Ttl};

let ledger = Ledger::new();
let started = ledger
    .start(
        &StartRequest::new("session-1", "tenant-a", "agent-1"),
        Instant::from_secs(1_000),
    )
    .expect("a start with an id, a tenant and an agent");
assert_eq!(started.session.status, SessionStatus::Provisioned);
assert_eq!(
    started.effects.iter().map(|effect| effect.kind()).collect::<Vec<_>>(),
    ["provision", "announce"]
);

let live = started
    .ledger
    .heartbeat(
        "session-1",
        &Telemetry::new(30.0, 4),
        Instant::from_secs(1_005),
    )
    .expect("a heartbeat on a session that has not ended");
assert_eq!(live.session.status, SessionStatus::Live);

let ended = live
    .ledger
    .end("session-1", "artifact://example/session-1")
    .expect("an end");
assert_eq!(ended.session.status, SessionStatus::Closed);
assert_eq!(ended.effects.len(), 3);

// A heartbeat on a terminal session is refused, and the refusal names the status.
let late = ended
    .ledger
    .heartbeat(
        "session-1",
        &Telemetry::new(30.0, 0),
        Instant::from_secs(1_010),
    )
    .expect_err("a session that ended does not heartbeat");
assert_eq!(late.code(), "session_already_ended");

// A sweep leaves terminal sessions alone, and a span of no time is refused.
let swept = ended
    .ledger
    .sweep(Instant::from_secs(9_000), Ttl::from_secs(30))
    .expect("a sweep");
assert!(swept.expired.is_empty());
assert_eq!(swept.ledger.len(), 1);
assert_eq!(
    ended
        .ledger
        .sweep(Instant::from_secs(9_000), Ttl::from_secs(0))
        .expect_err("a ttl must be positive")
        .code(),
    "ttl_not_positive"
);
```
