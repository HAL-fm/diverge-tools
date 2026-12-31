# disposition-dlq

Dead letters: the outcome that could not be completed, the one decision taken about it, and the
retry that did not touch it. A `DeadLetter` records one outcome, keyed by its own derived identity;
a `Disposition` records the single decision made about that outcome, and the store refuses a second
one; a requeue appends a new record that links to the original, so the first attempt is never
rewritten. A notice is assembled only from fields the caller allow-listed.

## Inputs and outputs

`DeadLetter::landed(id, outcome, Reason, instant, fields)` returns a `DeadLetter`.
`DeadLetters::new(store)` takes a `DlqStore`; `land`, `requeue`, `decide`, `record`, `chain`,
`view`, `disposition` and `notice` operate on it. `requeue` returns the retry record whose
`linked_id()` is the original and whose `attempt()` is the next number. `Disposition::new(outcome,
Decision, instant)` returns a `Disposition`; `DeadLetters::notice(outcome, &AllowList)` returns a
`NoticeBody` whose `text()` carries the allow-listed lines only. `DeadLetters::view(outcome)`
returns a `DispositionView`: the chain, the reason the outcome landed, and the decision if there is
one.

## Refusal codes

Every refusal is `Refusal` with a stable `code`:

| code | meaning |
|---|---|
| `empty_field` | a required string was empty or whitespace only |
| `invalid_token` | an identifier was empty, carried whitespace or a control character, or was too long |
| `invalid_name` | a reason code, field name or allowance was not a lowercase slug |
| `invalid_timestamp` | an instant was not RFC 3339 with a real date and an offset |
| `duplicate_field` | one record listed the same field name twice |
| `duplicate_record` | a record identifier the store already holds was recorded again |
| `outcome_already_landed` | an outcome that already has a record was landed again, making a second root |
| `duplicate_disposition` | an outcome that already has a decision was decided again |
| `unknown_record` | a record identifier nothing in the store holds was asked about |
| `unknown_outcome` | an outcome nothing in the store holds was decided or viewed |
| `outcome_abandoned` | a decision not to try again is in force, so a requeue was refused |
| `attempt_exhausted` | the attempt number is exhausted, so no further retry can be numbered |
| `retry_as_root` | a record that is a retry was offered as an original |
| `empty_allowance` | an allow list named no fields |
| `duplicate_allowance` | an allow list named the same field twice |
| `empty_notice` | no allow-listed field was present, so the notice would be empty |
| `conflict` | another write landed first, so this one was not applied |
| `store_failure` | the store behind the queue could not be read or written |

## Seams the caller supplies

`DlqStore` is two methods - load the queue at a revision, save it conditionally on that revision -
and it is a compare-and-swap seam: two writers that raced produce one winner and one refusal instead
of a silent overwrite. `MemoryStore` is the in-memory implementation; a durable one is the caller's.
Every instant arrives as text and is checked for shape, not compared against a clock, and the crate
reads no environment, socket or file.

## Example

```rust
use disposition_dlq::{
    AllowList, DeadLetter, DeadLetters, Decision, Disposition, MemoryStore, Reason,
};

let letters = DeadLetters::new(MemoryStore::new());
let record = DeadLetter::landed(
    "out-1",
    "out-1",
    Reason::new("upstream_timeout").expect("a coded reason"),
    "2026-12-26T10:00:00Z",
    [("target", "payments"), ("internal.trace", "tr-9f2a")],
)
.expect("a record");
letters.land(record).expect("the outcome lands");

// A requeue appends a retry that names the original; the original is untouched.
let retry = letters
    .requeue("out-1", "2026-12-26T10:05:00Z")
    .expect("another attempt");
assert_eq!(retry.linked_id(), Some("out-1"));
assert_eq!(retry.attempt(), 2);

// A notice carries the allow-listed field and nothing else.
let allow = AllowList::new(["target"]).expect("an allow list");
let notice = letters.notice("out-1", &allow).expect("a notice");
assert_eq!(notice.text(), "target: payments");

// One decision, and only one.
let decision = Disposition::new("out-1", Decision::Requeued, "2026-12-26T10:05:01Z")
    .expect("a disposition");
letters.decide(decision).expect("the decision is recorded");
```
