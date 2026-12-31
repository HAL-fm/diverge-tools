# retry-policy

A retry policy as a decision, not a loop. One failed request has an outcome, a method and an
attempt number, and this crate turns those into a decision: repeat after a delay, or stop for
a reason. Nothing here sends a request, sleeps, draws a random number or reads a clock - the
outcome arrives as a status or an error kind, the jitter arrives as a sample, and the
transport, the sleep and the randomness stay with the caller.

## Inputs and outputs

`RetryPolicy::new(base_delay, max_delay, max_attempts) -> Result<RetryPolicy, Refusal>`, then
either `should_retry(&Attempt) -> bool` or the full decision:

`decide(&Attempt, Option<RetryAfter>, JitterSample) -> Result<Decision, Refusal>`, where
`Decision` is `Retry { after: Delay }` or `Stop { reason: StopReason }`. `StopReason` is
`AttemptsExhausted`, `NotTransient` or `NotIdempotent`, answered in that order. The delay is
computed only when the answer is to repeat.

- `Attempt::new(number, Method::new(name))`, then `.with_status(u16)`, `.with_error(ErrorKind)`
  and `.declared_idempotent()`. Attempt numbers are 1-based.
- `JitterSample::new(f64)` in `[0, 1]`, with `JitterSample::FULL` and `JitterSample::ZERO` as
  the two ends. The delay is `sample * min(cap, base * 2 ** (attempt - 1))`.
- `parse_retry_after(Option<&str>)` reads ASCII decimal seconds; a positive value wins and is
  still capped, a zero falls through to the backoff.
- `OperationClass` (`metadata`, `create`, `provision`, `teardown`) sets a per-attempt `Timeout`
  and an attempt budget, and `resolve(policy)` answers a `ClassPolicy` whose budget is the
  minimum of the caller's and the class's.

Only probably-transient conditions are repeated: `429`, `500`, `502`, `503`, `504`, timeouts,
connect, read, write and close errors, and a remote protocol error. A method in
`IDEMPOTENT_METHODS` is repeated without being asked; anything else only when the caller
declares the operation safe. There is no idempotency key.

## Refusal codes

| code | means |
|---|---|
| `base_delay_not_finite` | the base delay is a NaN or an infinity |
| `base_delay_negative` | the base delay is negative |
| `max_delay_not_finite` | the max delay is a NaN or an infinity |
| `max_delay_negative` | the max delay is negative |
| `max_attempts_below_one` | the attempt budget is zero, so no request would ever be sent |
| `attempt_not_one_based` | an attempt number of zero was supplied |
| `jitter_sample_not_finite` | the jitter sample is a NaN or an infinity |
| `jitter_sample_below_zero` | the jitter sample is below `0` |
| `jitter_sample_above_one` | the jitter sample is above `1` |
| `unknown_class` | an operation class name nobody declares; the name is carried |

## Seams the caller supplies

The transport, the sleep and the randomness, by construction: this crate is the policy and
nothing else. The jitter sample is the caller's draw, which is what keeps the decision pure -
a caller that wants a different curve implements its own sampling, and one that wants no wait
passes `JitterSample::ZERO`. There is no clock, environment variable, file, socket or state, so
two runs of a replay produce the same rows and a test cannot flake on a second boundary. Class
resolution returns a new `ClassPolicy` and leaves the policy it was given unchanged, so a
policy resolved for one class does not carry that budget into the next.

## Example

This is the crate's doctest, so it runs under `cargo test -p retry-policy --doc`.

```rust
use retry_policy::{
    Attempt, ErrorKind, JitterSample, Method, OperationClass, RetryPolicy, StopReason,
};

let policy = RetryPolicy::new(0.5, 30.0, 3).expect("a finite base, a finite cap and a budget");

let unhealthy = Attempt::new(1, Method::new("GET"))
    .expect("an attempt is 1-based")
    .with_status(503);
assert!(policy.should_retry(&unhealthy));

// Full jitter is a caller's draw, not this crate's.
let decision = policy
    .decide(&unhealthy, None, JitterSample::FULL)
    .expect("attempt 1 is 1-based");
assert_eq!(
    decision.after().expect("a retry carries a delay").as_secs_f64(),
    0.5
);

// A method nobody declared safe is not repeated, whatever the status says.
let post = Attempt::new(2, Method::new("POST"))
    .expect("an attempt")
    .with_status(503);
let stopped = policy
    .decide(&post, None, JitterSample::FULL)
    .expect("a decision");
assert_eq!(stopped.reason(), Some(StopReason::NotIdempotent));

// A 404 beside a connect error is repeated: the error alone is transient.
let mixed = Attempt::new(2, Method::new("GET"))
    .expect("an attempt")
    .with_status(404)
    .with_error(ErrorKind::Connect);
assert!(policy.should_retry(&mixed));

// The class budget tightens the caller's policy and never widens it.
let tightened = OperationClass::Teardown.resolve(policy);
assert_eq!(tightened.policy().max_attempts(), 2);
assert_eq!(tightened.timeout().as_secs(), 120);
assert_eq!(policy.max_attempts(), 3);
```
