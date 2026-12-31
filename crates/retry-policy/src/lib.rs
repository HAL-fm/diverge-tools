//! A retry policy as a decision, not a loop.
//!
//! One failed request has an outcome, a method and an attempt number. [`RetryPolicy::decide`] turns
//! those into a [`Decision`]: repeat after a [`Delay`], or stop for a [`StopReason`]. Nothing here
//! sends a request, sleeps, draws a random number or reads a clock. The outcome arrives as a status
//! or an [`ErrorKind`], the jitter arrives as a [`JitterSample`], and the transport, the sleep and
//! the randomness stay with the caller.
//!
//! ```text
//! (status | error kind), method, attempt, declared idempotency
//!         |
//!         +--> should_retry --> bool
//!         +--> decide --------> Retry { after: Delay } | Stop { reason }
//!                                   |
//!              policy + attempt ----+--> delay_for --> Delay
//! ```
//!
//! # What is retried
//!
//! Only conditions that are probably transient:
//!
//! | outcome | repeated | why |
//! |---|---|---|
//! | `429` | yes | the server said later |
//! | `500`, `502`, `503`, `504` | yes | the upstream is unwell, the request is not at fault |
//! | a connect, read, write or pool timeout | yes | the request may never have arrived |
//! | a connect, read, write or close error | yes | the same |
//! | a remote protocol error | yes | the peer broke the conversation, not the request |
//! | `400`, `401`, `403`, `404` | no | the request or the credential is wrong; repeating repeats it |
//! | `409`, `422` | no | a conflict is an outcome the caller acts on, not a fault |
//! | a local protocol, redirect, decoding or proxy error | no | the fault is on this side of the wire |
//! | anything unclassified | no | an unclassified error is not evidence of a wobble |
//!
//! A status and an error kind are independent, as they were in the reference: either may qualify,
//! so a `404` that arrived beside a connect error is repeated because the error alone is transient,
//! and a `503` beside a decoding error is repeated because the status alone is.
//!
//! A status is judged by membership in [`RETRYABLE_STATUS`] and by nothing else. The crate does not
//! decide whether a status is a real one, and a status it has never seen is a verdict.
//!
//! # The method, and the flag
//!
//! A method in [`IDEMPOTENT_METHODS`] is repeated without being asked; every other method is
//! repeated only when the caller declares the operation safe with
//! [`Attempt::declared_idempotent`]. The method is a required argument
//! ([`Method`]): the reference accepted `None` and reached `None.upper()`, which raised
//! `AttributeError` when the earlier checks passed and returned `False` when they did not, so a
//! missing method was a crash or a verdict depending on the outcome.
//!
//! Comparison is ASCII case-insensitive -- `get` is `GET` -- and nothing is trimmed, so `POST ` with
//! a trailing space is not `POST` and is refused unless the caller declares it. Both spellings are
//! the reference's answer after its upper-case comparison.
//!
//! **There is no idempotency key.** The reference's docstring promised that supplying one made a
//! `POST` safe to repeat, and no code ever read such a parameter. Here the explicit declaration is
//! the only thing that counts, and the docs say so rather than offering a parameter that does
//! nothing.
//!
//! # The delay
//!
//! A Retry-After the server sent wins when it is a positive number of seconds, and is still capped
//! by [`RetryPolicy::max_delay`]: a mistaken or hostile `Retry-After: 86400` must not park the
//! caller for a day. A Retry-After of zero is not a wait and falls through to the backoff, exactly
//! as the reference's `> 0` gate did.
//!
//! Otherwise the delay is `sample * min(cap, base * 2 ** (attempt - 1))`: exponential with full
//! jitter. Full jitter rather than plain exponential, because a whole fleet retrying in lockstep on
//! the same base is how a recovering service is knocked over again. The sample is the caller's
//! draw in `[0, 1]`; [`JitterSample::FULL`] is the identity jitter the reference's tests injected,
//! and a sample of [`JitterSample::ZERO`] is a caller that has chosen to wait not at all.
//!
//! The exponent is computed by doubling with a saturation check instead of raising an integer and
//! converting it. The reference's `2 ** (attempt - 1)` is an unbounded integer, and converting it
//! to a float raised `OverflowError` from attempt 1025 with the default base -- an exception out of
//! a function whose job is to produce a number. Here a huge attempt number saturates: attempt 1025
//! and attempt 5000 and attempt `u32::MAX` all return the cap.
//!
//! # Every delay is finite
//!
//! [`Delay`] and [`RetryAfter`] can only be produced by this crate, and every producer establishes
//! that the number is finite and not negative:
//!
//! * a policy's base delay and cap are checked by [`RetryPolicy::new`], which refuses `NaN`,
//!   infinities and negative values with their own [codes](Refusal::code);
//! * a Retry-After is a decimal number of seconds, saturated at the largest finite `f64` if a
//!   server asks for more than one can represent;
//! * a jitter sample is checked to be finite and inside `[0, 1]` by [`JitterSample::new`], so the
//!   product of the sample and a finite cap cannot leave the finite range;
//! * the product is clamped to the cap, and the cap itself saturates at the largest finite `f64`.
//!
//! So no `NaN` and no infinity can come out of a policy value or a delay. The reference trusted
//! its callable: a negative sample produced a negative sleep and a `NaN` sample produced a `NaN`
//! one.
//!
//! # Operation classes
//!
//! [`OperationClass`] sets a per-attempt [`Timeout`] and an attempt budget: `metadata` (4 attempts,
//! 10 seconds), `create` (4, 30), `provision` (3, 600) and `teardown` (2, 120). A name outside the
//! four is [`Refusal::UnknownClass`]: applying one class's budgets to another class's work is how a
//! slow call gets truncated.
//!
//! The class budget is the **minimum** of the caller's policy and the class's, never the class's
//! outright. The class is a default, and an operator who tightened a budget must not have it
//! silently widened back to the class value. [`OperationClass::resolve`] returns a new
//! [`ClassPolicy`] and leaves the policy it was given unchanged: the reference assigned the budget
//! onto the caller's policy and returned the same object, so a policy first resolved for `teardown`
//! carried two attempts into a later `metadata` resolution.
//!
//! # Deviations from the reference, and why
//!
//! Each is a gotcha the story named, and each is pinned in `tests/gotchas.rs` beside the reference's
//! answer so a later reader can tell a decision from a drift:
//!
//! 1. **Class resolution does not mutate its input.** The reference returned the policy it was
//!    given after assigning onto it; this returns a new value.
//! 2. **A huge attempt saturates instead of overflowing.** The reference raised `OverflowError`
//!    from attempt 1025 with the default base.
//! 3. **Retry-After is ASCII decimal seconds only.** The reference's general-purpose parser also
//!    took `nan`, `inf`, underscore separators and non-ASCII digits. A negative value is absent
//!    here rather than a negative delay that the policy then ignores; both give the backoff. An
//!    HTTP date is absent in both.
//! 4. **The jitter sample is validated and the product is clamped.** A sample outside `[0, 1]` or
//!    non-finite is refused instead of becoming a negative or `NaN` delay.
//! 5. **The method is required and typed.** No absent method exists to raise from.
//! 6. **Policy values are validated.** A negative or non-finite delay and an attempt budget below
//!    one are refused with a stable code instead of producing a negative sleep or a policy that
//!    never retries.
//! 7. **No idempotency key.** The explicit declaration is the only thing that counts.
//! 8. **Attempt 0 is refused.** The reference computed `base * 2 ** -1`, so attempt 0 returned
//!    0.25 seconds with the default base; an attempt number is 1-based or it is not an attempt.
//!
//! # What is kept
//!
//! The attempt bound is at-least rather than greater-than, so attempt `max_attempts` is made and
//! not repeated. The reason order is the reference's. The class numbers are the reference's, and so
//! is the tightening rule. Retry-After wins before the exponent is computed, so a huge attempt
//! number with a Retry-After is answered from the header. A retry-after of zero falls through to
//! the backoff. Zero delays are allowed: a base or a cap of zero means repeat immediately.
//!
//! # Determinism
//!
//! Every function here is pure: the same policy, attempt and sample give the same decision and the
//! same delay on every host, in every process, in every order of calls. The crate reads no
//! environment variable, opens no file or socket, consults no clock and keeps no state, so two runs
//! of a replay produce the same rows and a test cannot flake on a second boundary. Ordering, where
//! it exists, compares fields; no rendered string is ever an identity or a tie-break.
//!
//! # Example
//!
//! ```rust
//! use retry_policy::{
//!     Attempt, ErrorKind, JitterSample, Method, OperationClass, RetryPolicy, StopReason,
//! };
//!
//! let policy = RetryPolicy::new(0.5, 30.0, 3).expect("a finite base, a finite cap and a budget");
//!
//! let unhealthy = Attempt::new(1, Method::new("GET"))
//!     .expect("an attempt is 1-based")
//!     .with_status(503);
//! assert!(policy.should_retry(&unhealthy));
//!
//! // Full jitter is a caller's draw, not this crate's.
//! let decision = policy
//!     .decide(&unhealthy, None, JitterSample::FULL)
//!     .expect("attempt 1 is 1-based");
//! assert_eq!(
//!     decision.after().expect("a retry carries a delay").as_secs_f64(),
//!     0.5
//! );
//!
//! // A method nobody declared safe is not repeated, whatever the status says.
//! let post = Attempt::new(2, Method::new("POST"))
//!     .expect("an attempt")
//!     .with_status(503);
//! let stopped = policy
//!     .decide(&post, None, JitterSample::FULL)
//!     .expect("a decision");
//! assert_eq!(stopped.reason(), Some(StopReason::NotIdempotent));
//!
//! // A 404 beside a connect error is repeated: the error alone is transient.
//! let mixed = Attempt::new(2, Method::new("GET"))
//!     .expect("an attempt")
//!     .with_status(404)
//!     .with_error(ErrorKind::Connect);
//! assert!(policy.should_retry(&mixed));
//!
//! // The class budget tightens the caller's policy and never widens it.
//! let tightened = OperationClass::Teardown.resolve(policy);
//! assert_eq!(tightened.policy().max_attempts(), 2);
//! assert_eq!(tightened.timeout().as_secs(), 120);
//! assert_eq!(policy.max_attempts(), 3);
//! ```

#![deny(missing_docs)]

pub mod attempt;
pub mod class;
pub mod error;
pub mod policy;
pub mod retry_after;

pub use attempt::is_retryable_status;
pub use attempt::{Attempt, ErrorKind, IDEMPOTENT_METHODS, Method, RETRYABLE_STATUS};
pub use class::{ClassPolicy, DEFAULT_CLASS, OperationClass, Timeout};
pub use error::Refusal;
pub use policy::{Decision, Delay, JitterSample, RetryPolicy, StopReason};
pub use retry_after::{RetryAfter, parse_retry_after};
