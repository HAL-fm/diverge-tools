# landing-evidence

Did a finished run produce work, and what lands it? A run that ends with nobody watching is
not work, it is a process that exited. This crate is the return path from a finished run to an
artifact a reader can point at, and it is deliberately only half of that path: it reads the
run as observations, decides whether there is anything to land, and returns the ordered plan
that lands it. Something outside the crate performs the steps and reports them back.

## Inputs and outputs

- `observe(&LandingRequest, &mut impl WorktreeInspector, &mut impl ForgeView, &mut impl
  LedgerView, &Policy) -> Result<Observations, Refusal>`. `LandingRequest::new(Tag::story,
  Tag::identity)` names the story and the identity landing it, with `.with_base(branch)` when
  the caller names a base. `Observations` carries the branch, the base and whether it was
  confirmed, the dirty and staged paths, the commits ahead of base, the commit log and the
  three answers read back from the seams.
- `plan_landing(&LandingRequest, &Observations, &Policy) -> Plan`, or `plan_checkpoint` for the
  narrower checkpoint plan. A `Plan` answers `steps()`, `kind()`, `branch()`, `base()`,
  `commits_ahead()`, `commit_log()`, `changes()`, `deviations()` and `closure()`.
- `Trail::start(plan)`, then `advance(StepStatus) -> Result<(), Refusal>` once per step, then
  `outcome() -> Outcome`. `Outcome::label()` names what happened, `landed()` and
  `is_complete_handoff()` are separate answers on purpose, and `deviations()` names every
  departure from a plain landing.

Commits ahead of base are the evidence of work: a branch that exists with nothing on it is a
run that did nothing, and a clean tree with nothing ahead is `no-change`, a legal end to a run.

## Refusal codes

| code | means |
|---|---|
| `malformed_tag` | a story or identity tag that is empty, too long, or not printable ASCII without spaces |
| `malformed_template` | a template with an unclosed slot, a closing brace that closes nothing, or a non-printable byte |
| `unknown_slot` | a template naming a slot this crate does not fill |
| `unreadable` | an observation could not be read, so the plan is not made rather than guessed |
| `halted` | a step was reported after a step whose failure stops the landing |
| `trail_complete` | a step was reported after the last one in the plan |

`Step::as_str`, `Outcome::label`, `SkipReason::as_str` and `Deviation::code` carry stable
spellings too, but they describe what a landing did, not why a call was refused.

## Seams the caller supplies

- `WorktreeInspector`: the branch, dirty and staged paths, commits ahead of a base, commit log.
- `ForgeView`: whether a branch exists, and whether an open pull request already has a head.
- `LedgerView`: the story's subject, and the comments already on it.
- `Policy`: the two base candidates, the artifact rules for a landing and for a checkpoint, and
  the texts a landing writes. `ArtifactRules` is data; extra paths go in with `with_directories`.
- The executor: credential reads, version-control invocations, the push, the forge and ledger
  calls and the closure write all live outside. The crate never runs a version-control tool or
  opens a file, so a plan is arithmetic over a value.

## Example

This is the crate's doctest, so it runs under `cargo test -p landing-evidence --doc`.

```rust
use std::cell::RefCell;
use std::rc::Rc;

use landing_evidence::{
    ForgeView, LandingRequest, LedgerView, Policy, ReadError, Tag, WorktreeInspector, observe,
    plan_landing,
};

/// One finished run, as the three seams would report it.
#[derive(Default)]
struct Run {
    dirty: Vec<String>,
    ahead: u32,
}

struct Worktree(Rc<RefCell<Run>>);
struct Forge(Rc<RefCell<Run>>);
struct Ledger(Rc<RefCell<Run>>);

impl WorktreeInspector for Worktree {
    fn branch(&mut self) -> Result<String, ReadError> {
        Ok("story/48-x".to_owned())
    }
    fn dirty_paths(&mut self) -> Result<Vec<String>, ReadError> {
        Ok(self.0.borrow().dirty.clone())
    }
    fn staged_paths(&mut self) -> Result<Vec<String>, ReadError> {
        Ok(Vec::new())
    }
    fn commits_ahead(&mut self, _base: &str) -> Result<u32, ReadError> {
        Ok(self.0.borrow().ahead)
    }
    fn commit_log(&mut self, _base: &str) -> Result<Vec<String>, ReadError> {
        Ok(vec!["48: the commit the branch is ahead by".to_owned()])
    }
}

impl ForgeView for Forge {
    fn branch_exists(&mut self, branch: &str) -> Result<bool, ReadError> {
        Ok(branch == "working")
    }
    fn open_pull_request(&mut self, _head: &str) -> Result<Option<String>, ReadError> {
        Ok(None)
    }
}

impl LedgerView for Ledger {
    fn story_subject(&mut self, _story: &Tag) -> Result<Option<String>, ReadError> {
        Ok(Some("landing evidence".to_owned()))
    }
    fn comments(&mut self, _story: &Tag) -> Result<Vec<String>, ReadError> {
        Ok(Vec::new())
    }
}

fn main() -> Result<(), landing_evidence::Refusal> {
    let run = Rc::new(RefCell::new(Run { dirty: vec![".agent-run-1.log".to_owned()], ahead: 0 }));
    let request = LandingRequest::new(Tag::parse("48")?, Tag::parse("worker")?);
    let policy = Policy::default();
    let observations = observe(
        &request,
        &mut Worktree(Rc::clone(&run)),
        &mut Forge(Rc::clone(&run)),
        &mut Ledger(Rc::clone(&run)),
        &policy,
    )?;
    let plan = plan_landing(&request, &observations, &policy);
    // Nothing but a run log, and nothing ahead: a clean tree would have been the same answer.
    assert_eq!(plan.kind(), landing_evidence::PlanKind::NoChange);
    Ok(())
}
```
