# append-only-ledger

Permanent allocation of one IPv4 block and one uid/gid pair per tenant. A tenant that has been given a
block or a host account keeps it: this crate decides which one, once, from state the caller supplies,
and never issues that number to anyone else. A release burns the number rather than returning it to
the pool, because a reassigned block or uid is a routing or ownership incident that nobody notices
for a week.

## Inputs and outputs

The caller builds a pool and a ledger, then asks for numbers:

- `Pool::parse("<cidr>", slot_prefix_len) -> Result<Pool, Refusal>` declares a block and the prefix
  length of one slot inside it. `Pool::new(Cidr, u8)` is the same from an already parsed block.
  `slots()`, `slot_size()`, `slot(index)` and `slot_of(block)` read it back.
- `SubnetLedger::new(pool)` starts empty. `SubnetLedger::from_state(pool, state)` resumes from state a
  caller read out of their own storage, refusing a state that contradicts itself.
- `allocate(&str) -> Result<Slot, Refusal>` issues the next free slot. `Slot::index()` is the slot
  number and `Slot::cidr()` the block. Allocating twice for one subject returns the same slot.
- `release(&str) -> Option<Burn>` removes the live row and records the number against the subject that
  held it. `None` means the subject held nothing. `Burn::subject()` and `Burn::index()` are the record.
- `verify(&str, Option<&str>) -> Result<Cidr, Refusal>` compares a reported block against the record and
  returns the record on agreement. `adopt(&str, &str) -> Result<Slot, Refusal>` records a reported block
  for a subject the ledger does not know, at the number reported.
- `allocation`, `allocations`, `releases`, `is_released`, `released_by` and `state()` read the ledger;
  `state()` returns the `LedgerState` the caller writes back.

`UidPool::new(base_uid, slots)` and `UidLedger` mirror all of it, with `Account::uid()` and
`Account::gid()` (the gid equals the uid, derived from one allocation) and `verify` taking
`Option<u32>`, so absence is `None` rather than the number zero.

Every list the crate returns is in an order it computed: allocations by subject in byte order,
releases by number ascending, refusals naming the lowest number.

## Refusal codes

| code | what it means |
|---|---|
| `invalid_cidr` | a block's text is not a readable IPv4 block |
| `invalid_pool` | a slot prefix is over 32, or wider than the pool's own block |
| `invalid_uid_pool` | a uid pool holds no slot, or runs past the top of the uid range |
| `allocation_outside_pool` | a supplied state holds a number the pool does not issue |
| `subject_held_twice` | a supplied state gives one subject two numbers |
| `slot_held_twice` | a supplied state gives one number two subjects |
| `slot_released_twice` | a supplied state releases one number twice |
| `slot_live_and_released` | a supplied state holds and releases one number |
| `pool_exhausted` | every subnet slot has been issued or released |
| `account_pool_exhausted` | every uid has been issued or released |
| `no_allocation` | the subject holds nothing, so there is nothing to compare |
| `subnet_conflict` | the recorded block and the reported one disagree, or the report cannot be read |
| `account_conflict` | the recorded uid and the reported one disagree |
| `observed_not_in_pool` | the reported number is not one this pool issues |
| `slot_burned` | the reported slot was released and may never be reissued |
| `slot_taken` | the reported slot is held by another subject |
| `uid_burned` | the reported uid was released and may never be reissued |
| `uid_taken` | the reported uid is held by another subject |

A refusal means nothing was written: a refused allocation consumed no slot, a refused adoption
recorded no number, and a refused state became no ledger at all. When several conditions fail at once
the refusal is chosen by a stated order over the conditions, not by whichever a walk met first.

## Seams the caller supplies

The crate owns no seam, because it owns no storage. State arrives as a `LedgerState` value and leaves
as a `LedgerState` value, and `&mut self` is the serialisation: a caller that shares a ledger between
threads puts it behind their own lock, and a caller with a database writes the rows in their own
transaction. That is safe here because the crate reads no file, socket, process, environment variable
or clock, has no dependencies and no `unsafe`, and returns a `Refusal` for every value it cannot
produce instead of a default. There is deliberately no default pool and no store trait: a pool the
crate chose would be one a caller hands out by forgetting to configure anything.

## Example

This is the crate's own doctest, with the hidden `main` wrapper written out.

```rust
use append_only_ledger::{Pool, SubnetLedger};

fn main() -> Result<(), append_only_ledger::Refusal> {
    let pool = Pool::parse("10.200.0.0/16", 24)?;      // 256 slots of /24
    let mut ledger = SubnetLedger::new(pool);

    let first = ledger.allocate("alpha")?;              // slot 0, 10.200.0.0/24
    assert_eq!(first.index(), 0);
    assert_eq!(ledger.allocate("alpha")?, first);       // idempotent: same slot, no second one

    let burn = ledger.release("alpha").expect("a release record");
    assert_eq!(burn.index(), 0);                        // slot 0 is burned, not freed
    assert_eq!(ledger.allocate("beta")?.index(), 1);    // never slot 0 again
    Ok(())
}
```
