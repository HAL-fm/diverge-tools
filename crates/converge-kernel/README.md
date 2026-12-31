# converge-kernel

The two halves of a convergence loop that are decision rather than effect: the declaration, meaning
what a manifest says must be true and what is wrong with it when it is wrong, and the decision,
meaning whether each declared system is converged and what a chain of procedures comes to, judged from
what was recorded rather than by doing the work again. Every effect sits behind a trait the caller
implements.

## Inputs and outputs

The caller declares a manifest, then decides over it:

- `DesiredState::new("cache")?` declares one system, `.with_fields(["endpoint"])` the identifiers it
  must carry, and `.with_procedure("cache.provision")` the procedure that realises it.
- `Procedure::new("cache.provision", Operation::Provision)?` declares one procedure, optionally
  chained to a parent and carrying `Announcement::new("cache.provisioned")?` events.
- `Manifest::from_declarations([desired], [procedure])` collects both. `validate() -> Vec<Finding>`
  reports every defect, `is_valid()` and `refusal()` reduce it to one answer.
- `decide(&Manifest, &O) -> Decision` where `O: Observe`. `Decision::verdict()` is `Verdict::Converged`,
  `Failed` or `Unknown`; `outcomes()` is one `SystemOutcome` per declared system in ascending system
  order, and `converged_systems()`, `failed_systems()` and `unknown_systems()` group them.
  A `SystemOutcome` carries the `Verdict`, the `missing_fields()` a failed present system lacked, and
  the `fault()` the observe seam answered with.
- `run_provision(&Manifest, &P) -> ProvisionReport` and `run_teardown` drive the same rule through the
  seams; the report's `transitions()` are what happened and its `confirmations()` are what that
  evidence confirms.
- `confirm_chains(&Manifest, &Records) -> Vec<Confirmation>` answers the chained procedures from
  recorded transitions and observations. `Records::holding(system, procedure, verdict)` seeds one, and
  `record_transition` and `record_observation` add more.

`unknown` is never treated as converged: an unobserved system is unknown, an observe seam that errors
leaves the system unknown, and a manifest converges only when it declares at least one system and
every one converged.

## Refusal codes

`Refusal`, from a declaration or a record:

| code | what it means |
|---|---|
| `empty_field` | a required string was empty or whitespace only |
| `invalid_name` | a name was empty, or not a lowercase slug of printable ASCII |
| `unknown_operation` | a procedure operation was not provision, teardown or observe |
| `invalid_manifest` | a manifest was admitted while carrying at least one finding; the findings travel with it |
| `duplicate_record` | a second transition or observation was offered for one key, so the first stands |

`Finding::code()`, one per defect a manifest can carry: `system_key_mismatch`, `undeclared_procedure`,
`empty_field_name`, `procedure_key_mismatch`, `undeclared_chain_target`, `empty_announcement`,
`duplicate_system`, `duplicate_procedure`. When several findings exist the refusal is the least one
under the finding order, so a caller routes on the same finding whatever order the manifest was built
in.

`ChainRefusal::as_str()`, one per reason a chain was not confirmed: `undeclared_target`,
`target_success_unobservable`, `target_not_converged`, `parent_not_converged`, `no_record`,
`observed_absent`, `observed_unknown`.

## Seams the caller supplies

Three traits, and nothing happens outside them:

- `Provision::provision(&self, system: &str) -> Result<Identifiers, Fault>`
- `Teardown::teardown(&self, system: &str) -> Result<(), Fault>`
- `Observe::observe(&self, system: &str) -> Result<Observation, Fault>`

`Fault` is a typed failure the crate carries rather than interprets. Records are data, so confirming a
chain needs no seam at all. The crate holds no system list, no host, no default manifest and no
credentials, and reads no environment, file, socket or clock, which is what makes a run a function of
the declaration and of what the caller passed in.

## Example

This is the crate's own doctest, with the hidden `main` wrapper written out.

```rust
use converge_kernel::{
    Announcement, DesiredState, Identifiers, Manifest, Observation, Observe, Procedure, Verdict,
    decide,
};

fn main() -> Result<(), converge_kernel::Refusal> {
    let desired = DesiredState::new("cache")?
        .with_fields(["endpoint"])
        .with_procedure("cache.provision");
    let procedure = Procedure::new("cache.provision", converge_kernel::Operation::Provision)?
        .with_announcements([Announcement::new("cache.provisioned")?]);
    let manifest = Manifest::from_declarations([desired], [procedure]);
    assert!(manifest.is_valid());

    /// An observer that answers with what the caller measured.
    struct Measured(Observation);
    impl Observe for Measured {
        fn observe(&self, _system: &str) -> Result<Observation, converge_kernel::Fault> {
            Ok(self.0.clone())
        }
    }

    let mut ids = Identifiers::new();
    ids.insert("endpoint".to_owned(), "cache.internal:6379".to_owned());
    let decision = decide(&manifest, &Measured(Observation::present(ids)));
    assert_eq!(decision.verdict(), Verdict::Converged);

    // The same system, unobserved, is not converged.
    let unobserved = decide(&manifest, &Measured(Observation::Unknown));
    assert_eq!(unobserved.verdict(), Verdict::Unknown);
    assert!(!unobserved.converged());
    Ok(())
}
```
