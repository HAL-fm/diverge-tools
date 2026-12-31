# reversal-plan

What undoing a recorded run would do, and what isolating a tenant would close. The first act reads a
run's recorded steps, refuses a run that a later run for the same tenant superseded, recognises a
run already reversed, and otherwise names the steps in reverse order. The second closes every access
path a tenant actually has, in a declared order, and reopens them in the opposite order. Both
produce a receipt. Nothing here reads a file, calls an adapter, writes a receipt or looks at a clock.

## Inputs and outputs

- `Record::run_start(tenant, run, Stamp)`, `Record::action(tenant, run, step, Stamp)` and
  `Record::run_end(tenant, run, Stamp)` - the caller's own log, in file order.
- `Runs::rebuild(&[Record], &Vocabulary::new('.', 1)) -> Result<Runs, Refusal>`, then
  `plan_reversal("run-1") -> Result<Plan, Refusal>`.
- `Plan::verdict() -> Verdict` (`Reversible`, `AlreadyReversed` or `Superseded`),
  `would_reverse() -> &[String]` (always the list the act will use), `findings()`, and
  `reverse(&[StepOutcome], actor, Instant, Option<Retention>) -> Result<Reversal, Refusal>`. The
  outcomes arrive positionally, one per planned step.
- `Reversal::is_complete()`, `completeness()`, `reversed()`, `failed()`, `retry_plan()` and
  `receipt() -> &Receipt`; `Receipt::render() -> String` is the bytes the caller appends.
- Isolation: `StoreView::read(vec![PathState::new("api", PathStatus::Ok)])?` or
  `StoreView::unavailable(vec!["api".to_owned()])?`, then
  `IsolationRequest::new(tenant, reason, actor, view, Instant)?`,
  `apply(Operation::Isolate, &[StepOutcome], &StoreOutcome)`.

A partial reversal is `Completeness::Partial`, and `retry_plan` plans exactly the steps that failed,
so a retry retries rather than reporting that everything was already done.

## Refusal codes

| code | what it means |
|---|---|
| `missing_reason` | the isolation reason was absent, empty or whitespace only |
| `unknown_run` | no record starts a run with this id |
| `superseded` | a later run for the same tenant supersedes this one |
| `plan_not_reversible` | `reverse` was called on a plan that names nothing to reverse |
| `outcome_count` | the outcome list is not the length of the plan |
| `unreadable_instant` | a log record carried an `at` that is not a number |
| `not_finite_instant` | an instant was not a finite number of seconds |
| `duplicate_path` | one access path was declared twice in one store view |
| `empty_path` | an access-path name was blank |
| `no_declared_paths` | the store was unavailable and the caller declared no paths to fall back on |

A finding is recorded rather than refused, and `Finding::code()` names it: `unparseable_action`,
`duplicate_start`, `partial_reversal`, `store_unavailable`, `no_open_paths`. The `ActionFault`
inside `unparseable_action` is `no_separator` or `empty_step`.

## Seams the caller supplies

| what would otherwise be ambient | what this crate takes |
|---|---|
| the activity log file | `Record` values, in file order |
| a store lookup for the tenant | `StoreView`, which says whether the read happened |
| one adapter call per step | `StepOutcome` per planned step, positionally |
| writing the receipt and the reversal marker | `Receipt::render`, and the caller's own append |
| the clock | `Instant`, supplied |
| the retention vocabulary | `Retention`, optional and rendered only when supplied |

No environment, no socket, no shell, no file, no randomness, no runtime dependencies.

## Example

```rust
use reversal_plan::{Instant, Record, Runs, Stamp, StepOutcome, Vocabulary};

fn main() -> Result<(), reversal_plan::Refusal> {
let records = vec![
    Record::run_start("acme", "run-1", Stamp::at_seconds(100.0)?),
    Record::action("acme", "run-1", "provision.identity", Stamp::at_seconds(101.0)?),
    Record::action("acme", "run-1", "provision.database", Stamp::at_seconds(102.0)?),
    Record::run_end("acme", "run-1", Stamp::at_seconds(103.0)?),
];
let runs = Runs::rebuild(&records, &Vocabulary::new('.', 1))?;

// The plan is the preview, and it names the steps whether or not anyone applies it.
let plan = runs.plan_reversal("run-1")?;
assert_eq!(plan.would_reverse().join(","), "database,identity");

// Applying it takes the outcome of each planned step, in that order.
let outcomes = [StepOutcome::Done, StepOutcome::Done];
let reversal = plan.reverse(&outcomes, "operator", Instant::ZERO, None)?;
assert!(reversal.is_complete());
assert!(reversal.receipt().render().contains("\"action\":\"rollback\""));
Ok(())
}
```
