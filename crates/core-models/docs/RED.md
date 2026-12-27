# RED: the trailing key parts are joined, and the collision is the point

The reference joins the parts of a composite key after the resource type with `-`
(`from_str`, `core/models.py` L83-91):

```python
elif len(parts) >= 3:
    # Join any trailing parts into instance_id
    return cls(domain=parts[0], resource_type=parts[1], instance_id="-".join(parts[2:]))
```

The obvious repair, on reading it, is to keep the parts distinct: the join is lossy, and
`a::b::c::d` and `a::b::c-d` become one key. Keeping the parts separate is tidier and is not the
port, so the port keeps the join and reports the collision instead, through
`CompositeKey::parse_with_parts`, which returns the trailing parts beside the key.

The regression test is `tests/gotchas.rs::gotcha_1_trailing_parts_join_with_a_hyphen`. It asserts
the joined instance, the parts list, and then that the two different strings render one key.

## The mutation

```
crates/core-models/src/key.rs
-                let instance = trailing.join("-");
+                let instance = trailing.join(":");
```

This is the "keep the parts distinguishable" repair: it uses the delimiter the parts were split on,
so `a::b::c::d` renders as `a::b::c:d` rather than collapsing into the key `a::b::c-d`.

## The evidence

Green before the mutation:

```
$ cargo test -p core-models --test gotchas -- --exact gotcha_1_trailing_parts_join_with_a_hyphen
running 1 test
test gotcha_1_trailing_parts_join_with_a_hyphen ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 15 filtered out; finished in 0.00s
```

Red with the mutation in place:

```
$ cargo test -p core-models --test gotchas -- --exact gotcha_1_trailing_parts_join_with_a_hyphen
running 1 test
test gotcha_1_trailing_parts_join_with_a_hyphen ... FAILED

failures:

---- gotcha_1_trailing_parts_join_with_a_hyphen stdout ----

thread 'gotcha_1_trailing_parts_join_with_a_hyphen' (3930463) panicked at crates/core-models/tests/gotchas.rs:59:5:
assertion `left == right` failed
  left: Some("c:d")
 right: Some("c-d")
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace


failures:
    gotcha_1_trailing_parts_join_with_a_hyphen

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 15 filtered out; finished in 0.00s
```

Green again after reverting the mutation:

```
$ cargo test -p core-models --test gotchas -- --exact gotcha_1_trailing_parts_join_with_a_hyphen
running 1 test
test gotcha_1_trailing_parts_join_with_a_hyphen ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 15 filtered out; finished in 0.00s
```

## Why the join stays

A key is the reference's identity for a resource, and a state event's `state_key` is written by the
deployer that produced it. A port that read `a::b::c::d` as a different key from `a::b::c-d` would
route the same stored event differently from the reference, which is the one thing a port of a
routing table cannot do. The cost, stated rather than hidden: two strings are one key, so a caller
that needs to tell them apart reads `parse_with_parts` and decides for itself.
