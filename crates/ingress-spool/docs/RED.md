# RED evidence: the collision check (gotcha 1)

The reference's name is a function of the clock, the process id and the host alone (`shim.py`,
lines 33-37), and its rename replaces whatever is there (`shim.py`, line 64). Measured: with the
clock frozen at 1800000000.123456, two deliveries leave one file, and it holds the second message.

`plan` therefore refuses a name that is already present. The regression test is
`tests/gotchas.rs::gotcha_1_an_occupied_name_yields_no_plan`, with
`tests/plan.rs::an_occupied_destination_name_is_refused` and
`tests/plan.rs::an_occupied_staging_name_is_refused` covering the two names.

## RED, run with the check removed

The check in `src/write.rs` was replaced with `let _ = existing;` - the reference's overwrite,
transplanted - and the three tests were run:

```
running 1 test
test gotcha_1_an_occupied_name_yields_no_plan ... FAILED

---- gotcha_1_an_occupied_name_yields_no_plan stdout ----

thread 'gotcha_1_an_occupied_name_yields_no_plan' panicked at
crates/ingress-spool/tests/gotchas.rs:29:58:
the name is taken: Plan { parts: NameParts { seconds: 1800000000, pid: 4242, micros: 123456,
host: "mail.example", suffix: None }, bytes: [83, 117, 98, 106, 101, 99, 116, 58, 32, 115, 101,
99, 111, 110, 100, 13, 10, 13, 10, 116, 119, 111] }

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 11 filtered out
```

```
---- an_occupied_staging_name_is_refused stdout ----

thread 'an_occupied_staging_name_is_refused' panicked at
crates/ingress-spool/tests/plan.rs:94:58:
the staging name is taken: Plan { parts: NameParts { seconds: 1800000000, pid: 4242, micros:
123456, host: "mail.example", suffix: None }, bytes: [83, 117, 98, 106, 101, 99, 116, 58, 32,
72, 101, 108, 108, 111, 13, 10, 13, 10, 66] }

---- an_occupied_destination_name_is_refused stdout ----

thread 'an_occupied_destination_name_is_refused' panicked at
crates/ingress-spool/tests/plan.rs:83:58:
the name is taken: Plan { parts: NameParts { seconds: 1800000000, pid: 4242, micros: 123456,
host: "mail.example", suffix: None }, bytes: [83, 117, 98, 106, 101, 99, 116, 58, 32, 72, 101,
108, 108, 111, 13, 10, 13, 10, 66] }

test result: FAILED. 7 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out
```

Each failure is a plan that exists for a name that is already there: the second message would have
been written under the first message's name, which is the reference's behaviour exactly. The check
was then restored, and the whole crate's suite is green.

## What the check does not cover

A caller that supplies neither a suffix nor a list of names gets the reference's behaviour and
nothing more, which is why the suffix ([`NameParts::new`](../src/name.rs)) exists beside the
refusal: uniqueness can be built into the name, not only checked after it.
