# action-authorization

Decides whether a single remediation action may fire, and answers with one typed refusal
when it may not. An action is unlocked only when five independent conditions all hold: the
policy grants it, the detector reported it at or above the crate's floor, the gate verdict
carries the action, no cooldown window is in force, and the measured action count for this
hour is below a declared cap. The action itself comes from the policy and from nowhere
else, so a gate verdict can withhold an action the policy names but cannot invent one.

## Inputs and outputs

`authorize(&Request) -> Outcome`. A `Request` is built by `Request::new(policy, verdict, reported)`
and narrowed with `.at(now)` (epoch seconds, `u64`), `.with_actions_this_hour(Reading<u64>)`
and `.with_last_action(Reading<LastAction>)`.

- `Policy::enforcing(action)` or `Policy::shadowed(action)`, then `.with_authority(bool)`,
  `.with_mode(Mode)`, `.with_shadow(bool)`, `.with_remediation(bool)`,
  `.with_max_actions_per_hour(u64)` and `.with_cooldown_seconds(u64)`. Nothing is defaulted.
- `GateVerdict::satisfied(action)` or `GateVerdict::unavailable()`, plus `Severity`, which is
  one of `Critical`, `Error`, `Warning` or `Info`.
- `Reading<T>` is either `Reading::known(value)` or `Reading::unread()`. `LastAction` is
  either `LastAction::Never` or `LastAction::At(u64)`, so "measured, nothing recorded" stays
  apart from "the store did not answer".

The answer is an `Outcome`, which is never partial: `is_authorized()`, `action() ->
Option<&str>`, `refusal() -> Option<&Refusal>` and `code() -> &'static str`. `checks()`
returns the whole `Assessment`, which answers `state(Check)` for each of the five conditions
and `refusal_for(Check)` for one condition at a time, so a caller can see the full picture
while the returned refusal stays a single value.

## Refusal codes

| code | means |
|---|---|
| `policy_withheld` | the policy does not grant the action; the cause names which statement was untrue |
| `reported_below_floor` | the severity the detector reported is below `Severity::FLOOR`, which is `critical` |
| `gate_withheld` | the gate's verdict did not carry the action; the cause says why |
| `cooldown_unread` | the last-action reading never arrived, so a cooldown may be in force |
| `cooldown_active` | the last action in scope is inside the declared window |
| `budget_cap_missing` | the policy declares no hourly cap, and an unnamed cap is not an unlimited one |
| `budget_unread` | the action count for this hour never arrived, so the cap cannot be checked |
| `budget_exhausted` | the measured count has reached the cap (the test is `count < cap`) |

Two refusals carry a nested cause, each with its own stable `code()`:

| cause | inside | means |
|---|---|---|
| `authority_not_granted` | `policy_withheld` | the gate is not enabled, is shadowed, or its mode is not enforce |
| `remediation_disabled` | `policy_withheld` | remediation is not enabled by the policy |
| `no_target_action` | `policy_withheld` | the policy names no action, so there is nothing to unlock |
| `unavailable` | `gate_withheld` | no verdict arrived at all |
| `not_satisfied` | `gate_withheld` | the verdict did not report its thresholds satisfied, or named no action |
| `other_action` | `gate_withheld` | the verdict was satisfied for an action the policy does not grant |

## Seams the caller supplies

Everything. The crate reads no clock, no environment, no file and no socket, and declares no
trait: the instant arrives as `Request::at`, the policy and the verdict arrive as values, and
the two measured facts arrive as `Reading`s that are either known or unread. The caller's
store is therefore the seam, and the type makes the interesting mistake impossible - a store
that did not answer cannot be handed over as a measured zero, and `Refusal::is_unknown()` says
whether a refusal came from an absence at all.

## Example

This is the crate's doctest, so it runs under `cargo test -p action-authorization --doc`.

```rust
use action_authorization::{
    GateVerdict, LastAction, Policy, Reading, Request, Severity, authorize,
};

let policy = Policy::enforcing("restart_container")
    .with_max_actions_per_hour(3)
    .with_cooldown_seconds(3600);
let request = Request::new(
    policy,
    GateVerdict::satisfied("restart_container"),
    Severity::Critical,
)
.at(1_000_000)
.with_actions_this_hour(Reading::known(0))
.with_last_action(Reading::known(LastAction::Never));

let outcome = authorize(&request);
assert!(outcome.is_authorized());
assert_eq!(outcome.action(), Some("restart_container"));
assert_eq!(outcome.code(), "authorized");

// The same request with a budget that never arrived is refused, not read as zero.
let unread = Request::new(
    Policy::enforcing("restart_container").with_max_actions_per_hour(3),
    GateVerdict::satisfied("restart_container"),
    Severity::Critical,
)
.at(1_000_000)
.with_last_action(Reading::known(LastAction::Never));
let refused = authorize(&unread);
assert!(!refused.is_authorized());
assert_eq!(refused.code(), "budget_unread");
assert_eq!(refused.action(), None);
```
