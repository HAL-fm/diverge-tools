# authority-check

Answers one question from declared data: may this producer run this procedure, at this instant? The
answer is composed from the participant record a registry holds, the grant keyword a procedure
requires, and the actor an attestation resolves to by first-match rules. A denial is not a verdict -
it is a `Refusal`, because a caller cannot drop an `Err` the way it can ignore a `false`.

## Inputs and outputs

`Gate::new(&dyn ParticipantRegistry, &dyn AttestationSource, &ResolutionRules)` builds the gate.
`with_commissions`, `with_confirmer`, `with_confidence_floor` and `with_grant_rules` add the optional
parts; a gate with none of them still decides, using a grant table that requires every procedure by
its own name.

`check(&Request) -> Result<Verdict, Refusal>` takes `Request::new(producer, procedure, Instant)`.
`Verdict` carries `participant`, `procedure`, `required_grant`, `grant`, `actor: ActorResolution`
(the actor, the rule that resolved it, the capabilities attested) and `confirmation`. A
`Confirmation` is `Commission { id }`, `Judged { choice, confidence, confirmed }` or `Absent`;
`Verdict::is_confirmed()` reports whether anything was written down beside the decision.

`Gate::required_grant(&str)` reports the keyword a procedure would require, which is usually the one
string an operator debugging a refusal needs.

In-memory implementations ship for tests: `InMemoryRegistry` (with `declare_alias`),
`InMemoryAttestation`, `InMemoryCommissions` and `StaticJudgement`.

## Refusal codes

| code | what it means |
|---|---|
| `empty_participant` | the producer is empty or whitespace only |
| `empty_procedure` | the procedure is empty or whitespace only |
| `unknown_participant` | the registry holds no record for the producer |
| `inactive_participant` | the record exists and its standing is not the active one |
| `missing_grant` | the participant carries no grants at all |
| `insufficient_grant` | the participant holds grants and none covers the required keyword |
| `attestation_unavailable` | the attestation source could not say what the host attests |
| `actor_unresolved` | no rule matched the attested signals, so no actor was resolved |
| `ambiguous_actor` | more than one rule matched and they name different actors |
| `invalid_rule` | a resolution rule is malformed, so the table was never built |
| `invalid_grant_rule` | a grant rule is malformed, so the table was never built |
| `invalid_commission` | a commission is malformed, so the table was never built |

The gate checks in one fixed order and stops at the first thing that is not true: identifiers,
record, standing, grant, attestation and actor resolution, then confirmation. That is why an
unauthorised producer is refused without the host being asked to attest at all.

## Seams the caller supplies

- `ParticipantRegistry` - the record for a producer, and nothing else about it.
- `AttestationSource` - what the host attests about itself, or why it cannot attest.
- `CommissionTable` - declared authority written before the work.
- `Confirmer` - a judgement, consulted only after authority exists and recorded only.
- `Instant` - the instant the request is evaluated at, passed in, so an expiry can be reproduced
  after the fact.
- `GrantRules` and `ResolutionRules` - declared data, validated as they are built.

The crate depends on nothing outside the standard library and reads no clock, file, socket or
environment.

## Example

```rust
use authority_check::{
    AttributeMatch, Conditions, Gate, InMemoryAttestation, InMemoryRegistry, Instant, Participant,
    Refusal, Request, ResolutionRules, Rule, Signals,
};

fn main() -> Result<(), Refusal> {
    // The instant is a parameter, so the same call replays to the same answer.
    let now = Instant::from_seconds(1_800_000_000);

    // What the host attests, and the rule that reads it.
    let signals = Signals::new()
        .with_capability("host-root")
        .with_attribute("worker_group", "Builders");
    let conditions = Conditions::any()
        .with_signal(
            "worker_group",
            AttributeMatch::ExactIgnoreCase("builders".to_owned()),
        )
        .requiring(authority_check::CapabilityRequirement::One(
            "host-root".to_owned(),
        ));
    let rules =
        ResolutionRules::unique([Rule::new("builder-flow", "actor:builder").when(conditions)])?;

    // Who may run it, and what the host says about itself.
    let registry = InMemoryRegistry::new([Participant::active("participant:builder")
        .with_grants(["repos:write"])]);
    let attestation = InMemoryAttestation::new(signals);

    let gate = Gate::new(&registry, &attestation, &rules);
    let verdict = gate.check(&Request::new("participant:builder", "repos:write", now))?;
    assert_eq!(verdict.grant, "repos:write");
    assert_eq!(verdict.actor_id(), "actor:builder");
    assert_eq!(verdict.actor.rule, "builder-flow");

    // A producer the registry does not know is refused by name, not by a false.
    let refusal = gate
        .check(&Request::new("participant:stranger", "repos:write", now))
        .expect_err("a producer with no record");
    assert_eq!(refusal.code(), "unknown_participant");
    Ok(())
}
```
