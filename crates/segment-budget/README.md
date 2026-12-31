# segment-budget

How much work a story gets before the wall clock decides. This crate does not schedule, queue
or kill anything: it answers one question at admission and at a checkpoint - is the next slice
worth paying for, and how big is it? The supervisor still owns the timer and takes the number
from here instead of guessing. Four verdicts, each defined by what the caller does with it:
continue with the given budget, extend before dispatch, split at a checkpoint, or close.

## Inputs and outputs

`decide(&SegmentRequest, &Policy, &Registry) -> Result<Decision, Error>`:

- `SegmentRequest::from_source(&dyn StorySource, story_id, SegmentPlan)` builds the story side
  from a source rather than from whatever the caller typed. A `SegmentPlan` carries the payer,
  the ward, the ward's context cap, the tokens and seconds already spent, an optional
  requested wall clock, and who asked and on whose behalf.
- A `StorySnapshot` carries the identifier, subject, state, attempt number, branch,
  description, acceptance criteria, remaining work and checkpoint.
- A `Decision` answers `verdict` (`Continue`, `Extend`, `Split` or `Close`), `reason_code`,
  `reason`, `budget` (seconds and tokens), `context` (the packet, its digest, the token
  estimate, the estimate's method and the cap), `cost` and `resume_from`. `to_json()` and
  `to_json_string()` render the contract shape.

The packet is story-shaped on purpose: the story, its acceptance criteria, the remaining work,
the checkpoint, the ward. Not the repository. A packet larger than the ward's cap is refused at
fetch rather than truncated at the model, and a segment with no attributed payer never executes.

## Refusal codes

This crate's refusals are typed enum values rather than strings, so a caller matches on them:

| `ErrorKind` | means |
|---|---|
| `Unattributed` | no payer, or an agent that does not classify as the payer role; the segment does not run |
| `Source` | the story source could not produce the snapshot |
| `Shape` | the contract payload was not the shape the segmenter accepts |
| `Packet` | the packet could not be assembled or digested |

A `Close` verdict always carries one of these reason codes, which are the strings a ledger
records:

| `ReasonCode` | means |
|---|---|
| `budget_granted` | budget granted at the policy default |
| `story_not_runnable` | the story is not in a state that can run |
| `budget_extended` | more wall clock than the default was granted |
| `checkpoint_required` | enough of the budget is spent that the segment should end at a checkpoint |
| `attempts_exhausted` | the attempt limit is spent |
| `cap_exceeded` | the packet does not fit the ward's context cap |
| `nothing_remaining` | no remaining work was named, so there is nothing to segment |

## Seams the caller supplies

- `StorySource`: `snapshot(&str) -> Result<StorySnapshot, Error>`. `MapStories` is the in-crate
  implementation; an issue tracker, a ledger or a file is the caller's.
- The naming `Registry`: the payer must classify as the policy's payer role, so which tokens
  count as participants is the deployment's decision rather than a pattern here.
- `Policy`, which is data: the default and maximum seconds, the token cap, the fraction of the
  window at which to split, the attempt limit, the payer role and the runnable states, compared
  case-insensitively.
- The timer and the clock: this crate reads neither. `elapsed_s` and `requested_seconds` arrive
  on the request, and the digest is taken by the workspace's canonical JSON rule.

## Example

This is the crate's doctest, so it runs under `cargo test -p segment-budget --doc`.

```rust
use naming_profile::Profile;
use segment_budget::{
    MapStories, Policy, ReasonCode, SegmentPlan, SegmentRequest, StorySnapshot, Verdict, decide,
};

let registry = Profile::default_profile()
    .to_role_registry()
    .expect("the default profile renders");

let mut stories = MapStories::new();
stories.insert(StorySnapshot {
    id: "story-1".to_owned(),
    subject: "Pass the context cap into the dispatch payload".to_owned(),
    state: "Running".to_owned(),
    attempt: 1,
    branch: Some("feat/context-cap".to_owned()),
    description: "The cap has to reach the payload.".to_owned(),
    acceptance: vec!["the cap is passed".to_owned()],
    remaining_work: vec!["write the payload field".to_owned()],
    checkpoint_sha: None,
});

let plan = SegmentPlan {
    agent: "diverge:participant:bob".to_owned(),
    ward: "surgical".to_owned(),
    context_cap_tokens: 26_000,
    consumed_tokens: 400,
    elapsed_s: 300,
    ..SegmentPlan::default()
};

let request =
    SegmentRequest::from_source(&stories, "story-1", plan).expect("the story is in the source");
let decision = decide(&request, &Policy::default(), &registry).expect("a paid segment decides");

assert_eq!(decision.verdict, Verdict::Continue);
assert_eq!(decision.reason_code, ReasonCode::BudgetGranted);
assert_eq!(decision.budget.seconds, 1_800);
assert_eq!(decision.cost.payer, "diverge:participant:bob");
assert!(!decision.cost.priced);

// A segment with no attributed payer never executes.
let mut unpaid = request.clone();
unpaid.plan.agent = String::new();
let refused = decide(&unpaid, &Policy::default(), &registry).expect_err("no payer, no segment");
assert_eq!(refused.kind(), segment_budget::ErrorKind::Unattributed);
```
