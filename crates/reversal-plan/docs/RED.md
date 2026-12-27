# RED evidence: the dry-run preview (gotcha 1)

The reference's `rollback` computes its steps only when it is applying (`engine.py`, line 857):

```python
steps = list(reversed(run.actions)) if apply else []
```

A dry run is the default and the operator's only preview, so a dry-run rollback of a ten-step run
answered `would_reverse: []`. The crate computes the reversed steps whether or not anyone applies
them, and `Plan::would_reverse` is the list `Plan::reverse` is held to.

## The regression test

`tests/gotchas.rs::gotcha_1_the_preview_shows_the_steps_the_act_will_use` asserts three things:

1. the reference's rule, restated in the test as `reference_would_reverse(false, ...)`, is empty;
2. `plan.would_reverse()` is the recorded order reversed, and equals what the reference names only
   when applying;
3. an outcome list of a different length is refused, so the act cannot silently skip the preview.

## RED, run against the guard restored

With `Runs::plan_reversal` changed to `steps: Vec::new()` in place of the reversed steps - the
reference's guard, transplanted - the test fails on the second assertion:

```
running 3 tests
test gotcha_10_a_duplicate_start_is_a_finding_and_one_run ... ok
test gotcha_1_the_preview_shows_the_steps_the_act_will_use ... FAILED
test gotcha_11_retention_is_caller_data_and_is_not_validated ... ok

---- gotcha_1_the_preview_shows_the_steps_the_act_will_use stdout ----

thread 'gotcha_1_the_preview_shows_the_steps_the_act_will_use' panicked at
crates/reversal-plan/tests/gotchas.rs:46:5:
assertion `left == right` failed
  left: ""
 right: "dns,ingress,chat,forge,mesh,application,host,secrets,database,identity"

test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 14 filtered out
```

The guard was then removed and the whole crate's suite is green. The failing case is a `left: ""`,
which is exactly what the reference's operator saw: a preview with nothing in it.
