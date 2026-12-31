# request-play

Bounded agent-to-agent requests, and reusable plays for a story loop. A request carries an answer
requirement, an expiry, a scoring rule and evidence, so a request that cannot end, cannot be judged or
carries nothing to read cannot exist. A play declares its steps and what each needs first, and is
checked before it exists. Both fail closed, and both are judged from an instant the caller supplies.

## Inputs and outputs

- `RequestDraft::new().with_id(..).with_requester(..).with_respondent(..).with_body("..")
  .with_answer(AnswerRequirement::score(true)?).with_expiry(instant).with_scoring(rule)
  .with_evidence(vec![Evidence::new(subject, digest)])`, then `Request::build(draft, built_at)`.
  The draft holds optional parts; the request holds all of them.
- `AnswerRequirement::new(shape, min_bytes, requires_evidence)`, `::verdict(min_bytes, ..)` and
  `::score(..)` pin the answer. `ScoringRule::new(floor, ceiling, Direction::Higher)` is the declared
  range and the winning direction. `Evidence::new(subject: RoleId, digest)` is a content address.
- `Request::admits(now) -> Result<(), Refusal>`, `is_spent_at(now)`, `judge_answer(&Answer, now)` and
  `judge_bid(&Bid, now)` all take the instant as an argument. `expiry()`, `scoring()`, `evidence()`,
  `id()`, `requester()`, `respondent()` and `body()` read the request.
- `Answer::verdict(&request, text)`, `Answer::prose(..)`, `Answer::scored(&request, score, text)`,
  `.with_score(..)`, `.citing(vec![..])`, `.authored_by(role)` build the reply; `Bid::new(bidder,
  score).citing(..)` builds a bid.
- The one success value is `Accepted`: `request()`, `part()`, `at()`, `score()`. It is built in one
  place, after everything it reports on has been checked.
- `Play::build(id, title, steps)` and `Playbook` take `Step::new(role_id).after(..).playing(..)`;
  `Play::steps_in_order()` is a stable topological order that depends on the declared dependencies and
  the identifiers, not on the order the steps were supplied in.

`Role` is a namespace and a role name, `RoleId` adds a local name, and no role name is hardcoded here.

## Refusal codes

Five error types, each with stable codes. On `Refusal`, from judging an answer or a bid:
`expired`, `answer_shape_mismatch`, `answer_too_short`, `missing_score`, `unexpected_score`,
`evidence_required`, `score_not_finite`, `score_out_of_range`, `bid_not_from_respondent`,
`answer_for_other_request`, `answer_not_from_respondent`, `malformed_evidence`, `duplicate_evidence`.

| code | raised by | what it means |
|---|---|---|
| `missing_identifier` `missing_requester` `missing_respondent` | `RequestError` | a part the request cannot exist without is absent |
| `missing_answer_requirement` `missing_expiry` `missing_scoring_rule` `missing_evidence` | `RequestError` | the request would never end, could not be judged, or had nothing to read |
| `empty_body` | `RequestError` | the body is empty or whitespace only |
| `requester_is_respondent` | `RequestError` | one party is on both sides |
| `expiry_not_after` | `RequestError` | the expiry is not after the instant the request was built at |
| `invalid_answer_shape` | `DeclarationError` | a shape is not `verdict`, `score` or `text` |
| `invalid_answer_requirement` | `DeclarationError` | a requirement pins zero bytes, so it accepts anything |
| `invalid_direction` | `DeclarationError` | a direction is neither `higher` nor `lower` |
| `invalid_scoring_rule` | `DeclarationError` | a bound is not finite, or the floor is not below the ceiling |
| `identifier_segment_empty` `identifier_segment_overlong` | `IdentError` | a segment is empty, or longer than 128 bytes |
| `identifier_segment_padded` `identifier_segment_byte` `identifier_segment_edge` | `IdentError` | a segment carries padding, a forbidden character, or a leading or trailing separator |
| `empty_playbook` `empty_play` `empty_title` | `PlayError` | a book has no plays, a play has no steps, a title is blank |
| `duplicate_play` `duplicate_step` | `PlayError` | one identifier is declared twice |
| `undeclared_step` `undeclared_play` | `PlayError` | a dependency or a delegation names nothing declared |
| `self_referencing_step` `self_referencing_play` | `PlayError` | a step needs itself, or delegates to its own play |
| `step_cycle` `play_cycle` | `PlayError` | the dependencies cannot be ordered at all |

A score outside the declared range is refused with the range it missed, never clamped into it.

## Seams the caller supplies

No trait and no clock. The two instants a request is built at and judged at are arguments, so a
decision can be replayed at the instant it was recorded and no test sleeps. The roles arrive as data,
the answer requirement, the scoring rule and the evidence all arrive as values, and nothing else is
read: no environment, filesystem, network, process or runtime dependency of any kind.

That is safe because the crate has no ambient authority to default from: an expiry is required rather
than assumed, the direction that wins a score is declared rather than chosen, and the single
acceptance type can only be produced after the whole request, answer or bid has been checked.

## Example

This is the crate's own doctest, verbatim.

```rust
use request_play::{
    Answer, AnswerRequirement, Direction, Evidence, Instant, Request, RequestDraft, Role, RoleId,
    ScoringRule,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let asker = RoleId::new(Role::in_default_namespace("requester")?, "alpha")?;
    let respondent = RoleId::new(Role::in_default_namespace("respondent")?, "beta")?;
    let subject = RoleId::new(Role::in_default_namespace("subject")?, "gamma")?;

    // Both instants are the caller's: the crate has no clock to read.
    let built_at = Instant::from_secs(1_800_000_000);
    let request = Request::build(
        RequestDraft::new()
            .with_id(RoleId::new(Role::in_default_namespace("request")?, "one")?)
            .with_requester(asker)
            .with_respondent(respondent)
            .with_body("what does the run cost")
            .with_answer(AnswerRequirement::score(false)?)
            .with_expiry(built_at.plus_secs(600))
            .with_scoring(ScoringRule::new(0.0, 10.0, Direction::Higher)?)
            .with_evidence(vec![Evidence::new(subject, "0123456789abcdef")]),
        built_at,
    )?;

    let judged_at = built_at.plus_secs(60);
    let accepted = request.judge_answer(&Answer::scored(&request, 7.5, "about an hour"), judged_at)?;
    assert_eq!(accepted.score(), Some(7.5));

    // A score above the declared range is refused, not clamped into it.
    let high = request.judge_answer(&Answer::scored(&request, 11.0, "more"), judged_at);
    assert_eq!(high.expect_err("outside 0..=10").code(), "score_out_of_range");

    // The expiry is the first instant the request is no longer admitted.
    let late = request.judge_answer(&Answer::scored(&request, 1.0, "late"), request.expiry());
    assert_eq!(late.expect_err("spent").code(), "expired");
    Ok(())
}
```
