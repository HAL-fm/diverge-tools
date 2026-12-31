# procedure-manifest

A procedure declared as data, and everything derived from that declaration by one rule. A
`Procedure` is a name and a list of `Step`s; a step declares the pre-hooks and post-hooks that run
around it and the child procedures it invokes. Nothing here executes a step's work, so a run is a
function of the declaration and of what the caller passed in, and the same declaration run twice
produces the same identities, the same evidence and the same queue.

## Inputs and outputs

`Step::new(name)` with `with_pre_hook` and `with_post_hook`, then `Procedure::new(name, steps)`.
`Runner::new(&procedure, &queue).run(step_name, &dyn HookRunner, &dyn StepBody)` returns a
`StepOutcome` that always carries `Evidence` - identity, status, a coded reason, and the hook and
stage when a hook refused. `MemoryBackflow::drain()` returns the queued `BackflowEntry` values in
ascending identity order and empties the queue. `Plan` lists a step's hooks in declaration order.

## Refusal codes

| code | meaning |
|---|---|
| `empty_field` | a required string was empty or whitespace only |
| `invalid_name` | a name was not a lowercase slug, or was too long |
| `invalid_token` | a token was empty, carried whitespace or a control character, or was too long |
| `invalid_identity` | an identity text is not this kind of identity in the canonical form the crate derives |
| `no_steps` | the procedure declared no steps |
| `duplicate_step` | the procedure declared the same step name twice |
| `duplicate_hook` | a step declared the same hook name twice, in one stage or across both |
| `duplicate_child` | a step declared the same child procedure twice |
| `undeclared_step` | a step was named that the procedure does not declare; no step is implied |
| `store_failure` | the backflow queue could not be read or written |
| `backflow_unrecorded` | a failed step's entry could not be queued; the refusal carries the outcome so its evidence is not lost |

## Seams the caller supplies

`StepBody` performs a step's work and `HookRunner` performs a hook, both answering `Result<(),
Fault>` where a `Fault` is a coded reason. `BackflowStore` is the queue; `MemoryBackflow` is the
in-memory implementation with the same rules a durable store owes. Roles are data - hooks are
declared under a role and a name - so a deployment can name its own. Nothing here reads a clock, a
counter, a random source, the environment, a file or a socket.

## Example

```rust
fn main() -> Result<(), procedure_manifest::Refusal> {
use procedure_manifest::{
    BackflowStore, Fault, Hook, HookRunner, MemoryBackflow, Procedure, ROLE_AUTHORITY, Runner,
    Stage, Step, StepBody, StepRef,
};

let step = Step::new("collect")?
    .with_pre_hook(Hook::new(ROLE_AUTHORITY, "scope")?)?
    .with_post_hook(Hook::new("evidence", "record")?)?;
let procedure = Procedure::new("onboarding", [step])?;

struct Hooks;
impl HookRunner for Hooks {
    fn run(&self, _step: &StepRef<'_>, _stage: Stage, _hook: &Hook) -> Result<(), Fault> {
        Ok(())
    }
}

/// A body that carries the fault it will answer with.
struct Body {
    fault: Fault,
}

impl StepBody for Body {
    fn perform(&self, _step: &StepRef<'_>) -> Result<(), Fault> {
        Err(self.fault.clone())
    }
}

let queue = MemoryBackflow::new();
let runner = Runner::new(&procedure, &queue);
let body = Body {
    fault: Fault::new("no_readings")?,
};
let outcome = runner.run("collect", &Hooks, &body)?;

assert!(outcome.is_failure());
assert_eq!(outcome.evidence().code(), "no_readings");
let drained = queue.drain()?;
assert_eq!(drained.len(), 1);
assert_eq!(drained[0].code(), "no_readings");
Ok(())
}
```
