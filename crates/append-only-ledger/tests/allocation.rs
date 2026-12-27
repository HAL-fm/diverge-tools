//! The ported behaviours: allocation, burning, adoption, exhaustion, and the two ledgers.
//!
//! Every test that came from the reference cites it, with the reference's own test name, so a
//! reader can compare the two suites. Two of the reference's tests are adapted rather than ported,
//! and both say so where they stand:
//!
//! - the file-store tests, because persistence is the caller's here: the state goes out as rows and
//!   comes back as rows, which is what a caller writes to a file or a table;
//! - the thread test, because a ledger here is `&mut self` rather than a re-entrant lock, so the
//!   unique-number property is kept and the mechanism is stated instead of reproduced.

use append_only_ledger::{
    LedgerState, Pool, Refusal, StateFault, SubnetLedger, UidLedger, UidPool,
};

/// The pool the reference's tests use: 10.200.0.0/16 cut into 256 `/24` slots.
fn pool() -> Pool {
    Pool::parse("10.200.0.0/16", 24).expect("the reference's pool")
}

fn ledger() -> SubnetLedger {
    SubnetLedger::new(pool())
}

fn uid_ledger() -> UidLedger {
    UidLedger::new(UidPool::new(20000, 40000).expect("the reference's uid pool"))
}

// -- the regression --------------------------------------------------------- #

// ported: tests/test_ledger.py::test_deleting_a_tenant_does_not_renumber_the_others
#[test]
fn deleting_a_tenant_does_not_renumber_the_others() {
    let mut ledger = ledger();
    for subject in ["alpha", "beta", "gamma", "delta"] {
        ledger.allocate(subject).expect("a slot");
    }

    let before: Vec<String> = ["alpha", "gamma", "delta"]
        .iter()
        .map(|subject| ledger.cidr(subject).expect("a block").to_string())
        .collect();
    // `beta` sorts first in the reference's own suite: the tenant whose deletion used to move
    // everyone after it.
    ledger.release("beta").expect("a release record");
    let after: Vec<String> = ["alpha", "gamma", "delta"]
        .iter()
        .map(|subject| ledger.cidr(subject).expect("a block").to_string())
        .collect();

    assert_eq!(after, before, "a deletion moved a tenant's subnet");
}

// ported: tests/test_ledger.py::test_renumbering_would_break_adoption
#[test]
fn renumbering_would_break_adoption() {
    let mut ledger = ledger();
    ledger.allocate("alpha").expect("a slot");
    ledger.allocate("gamma").expect("a slot");
    ledger.release("alpha").expect("a release record");

    // gamma keeps its network; alpha's old slot is never reissued
    assert_eq!(
        ledger.cidr("gamma").expect("a block").to_string(),
        "10.200.1.0/24"
    );
    let fresh = ledger.allocate("omega").expect("a slot");
    assert_eq!(
        fresh.index(),
        2,
        "a burned index was handed to a new tenant"
    );
    assert_eq!(
        ledger.cidr("omega").expect("a block").to_string(),
        "10.200.2.0/24"
    );
}

// ported: tests/test_ledger_pipeline.py::test_the_original_bug_is_fixed_end_to_end
#[test]
fn a_deletion_does_not_change_what_a_later_provision_computes() {
    let mut ledger = ledger();
    let before: Vec<String> = ["alpha", "beta", "gamma", "delta"]
        .iter()
        .map(|subject| ledger.allocate(subject).expect("a slot").cidr().to_string())
        .collect();

    ledger.release("beta").expect("a release record");

    // A provision of an existing tenant reads its number and derives the block from it, which is
    // where the old slug-indexed allocator drifted.
    let after: Vec<String> = ["alpha", "gamma", "delta"]
        .iter()
        .map(|subject| {
            let held = ledger.allocation(subject).expect("a recorded slot");
            held.cidr().to_string()
        })
        .collect();

    assert_eq!(
        after,
        [before[0].clone(), before[2].clone(), before[3].clone()]
    );
}

// ported: tests/test_ledger_pipeline.py::test_subnets_are_distinct_across_tenants
#[test]
fn subnets_are_distinct_across_tenants() {
    let mut ledger = ledger();
    let mut blocks: Vec<String> = Vec::new();
    for subject in ["a", "b", "c", "d", "e"] {
        blocks.push(ledger.allocate(subject).expect("a slot").to_string());
    }
    blocks.sort();
    blocks.dedup();
    assert_eq!(blocks.len(), 5, "two tenants share a subnet: {blocks:?}");
}

// ported: tests/test_ledger_pipeline.py::test_reprovisioning_a_tenant_keeps_its_subnet
#[test]
fn reprovisioning_a_tenant_keeps_its_subnet() {
    let mut ledger = ledger();
    ledger.allocate("alpha").expect("a slot");
    ledger.allocate("beta").expect("a slot");
    let first = ledger.allocate("alpha").expect("the same slot");
    assert_eq!(first.index(), 0);
    assert_eq!(
        ledger.state().allocations.len(),
        2,
        "a re-run allocated a second number"
    );
}

// -- allocation ------------------------------------------------------------- #

// ported: tests/test_ledger.py::test_allocation_is_stable_within_a_process
#[test]
fn allocation_is_stable_within_a_process() {
    let mut ledger = ledger();
    let first = ledger.allocate("acme").expect("a slot");
    assert_eq!(ledger.allocate("acme").expect("the same slot"), first);
    assert_eq!(
        ledger.cidr("acme").expect("a block"),
        first.cidr(),
        "the recorded block and the allocated one are the same"
    );
}

// ported: tests/test_ledger.py::test_allocation_is_stable_across_a_restart
#[test]
fn allocation_is_stable_across_a_restart() {
    // The caller's rows are the store. A second ledger built from them is a restarted process.
    let mut first = ledger();
    let index = first.allocate("acme").expect("a slot").index();
    first.allocate("beta").expect("a slot");
    let rows = first.state();

    let mut second = SubnetLedger::from_state(pool(), rows).expect("a consistent state");
    assert_eq!(
        second.allocation("acme").expect("a recorded slot").index(),
        index
    );
    assert_eq!(
        second.allocate("acme").expect("the same slot").index(),
        index,
        "acme got a new index after restart"
    );
}

// ported: tests/test_ledger.py::test_indices_are_never_reissued
#[test]
fn indices_are_never_reissued() {
    let mut ledger = ledger();
    let a = ledger.allocate("a").expect("a slot").index();
    let b = ledger.allocate("b").expect("a slot").index();
    ledger.release("a").expect("a release record");
    let c = ledger.allocate("c").expect("a slot").index();
    assert!(c != a && c != b, "a released index came back: {a} {b} {c}");
}

// ported: tests/test_ledger.py::test_allocating_never_returns_a_live_index
#[test]
fn allocating_never_returns_a_live_index() {
    // A state merged from two stores: a live number above a counter that sits low.
    let mut ledger = SubnetLedger::from_state(
        pool(),
        LedgerState {
            allocations: vec![("x".to_owned(), 5)],
            released: Vec::new(),
            next_index: 1,
        },
    )
    .expect("a consistent state");
    let next = ledger.allocate("new").expect("a slot");
    assert!(
        next.index() > 5,
        "the next allocation must clear every taken index, and answered {}",
        next.index()
    );
}

// -- burning ---------------------------------------------------------------- #

#[test]
fn a_release_hands_out_the_next_slot_and_never_the_released_one() {
    let mut ledger = ledger();
    assert_eq!(ledger.allocate("a").expect("a slot").index(), 0);
    assert_eq!(ledger.allocate("b").expect("a slot").index(), 1);
    let burned = ledger.release("a").expect("a release record");
    assert_eq!(burned.index(), 0);
    assert_eq!(
        ledger.allocate("c").expect("a slot").index(),
        2,
        "the released slot was handed out again"
    );
    assert!(ledger.is_released(0));
    assert_eq!(ledger.released_by(0), Some("a"));
}

// ported: tests/test_ledger.py::test_uid_ledger_never_recycles_burned_slots
#[test]
fn repeated_release_and_allocate_cycles_never_resurrect_an_old_slot() {
    let mut ledger = ledger();
    let mut seen: Vec<u32> = Vec::new();
    for round in 0..12u32 {
        let subject = format!("tenant-{round}");
        let slot = ledger.allocate(&subject).expect("a slot");
        assert_eq!(slot.index(), round, "a cycle did not advance by one");
        assert!(!seen.contains(&slot.index()), "a slot came back");
        seen.push(slot.index());
        let burned = ledger.release(&subject).expect("a release record");
        assert_eq!(burned.index(), slot.index());
    }
    assert_eq!(seen.len(), 12);
    assert_eq!(ledger.allocate("fresh").expect("a slot").index(), 12);
    assert_eq!(ledger.state().allocations.len(), 1);
    assert_eq!(ledger.state().released.len(), 12);
}

#[test]
fn a_state_whose_counter_sits_low_cannot_reissue_a_released_slot() {
    // The release records are the second representation of a burn, and they alone are enough.
    let mut ledger = SubnetLedger::from_state(
        pool(),
        LedgerState {
            allocations: Vec::new(),
            released: vec![(0, "gone".to_owned()), (1, "gone-too".to_owned())],
            next_index: 0,
        },
    )
    .expect("a consistent state");
    assert_eq!(ledger.allocate("fresh").expect("a slot").index(), 2);
}

#[test]
fn releasing_a_subject_that_holds_nothing_records_nothing() {
    let mut ledger = ledger();
    ledger.allocate("a").expect("a slot");
    assert!(ledger.release("nobody").is_none());
    let burned = ledger.release("a").expect("a release record");
    assert_eq!(burned.index(), 0);
    assert!(
        ledger.release("a").is_none(),
        "a second release records nothing"
    );
    assert_eq!(ledger.state().released.len(), 1);
}

#[test]
fn a_released_subject_that_is_allocated_again_gets_a_new_number() {
    // Kept from the reference: the number is burnt, so the subject is not restored to it.
    let mut ledger = ledger();
    ledger.allocate("a").expect("a slot");
    ledger.release("a").expect("a release record");
    assert_eq!(ledger.allocate("a").expect("a slot").index(), 1);
    assert_eq!(
        ledger.cidr("a").expect("a block").to_string(),
        "10.200.1.0/24"
    );
}

// -- exhaustion ------------------------------------------------------------- #

// ported: tests/test_ledger.py::test_pool_is_exhausted_loudly
#[test]
fn pool_is_exhausted_loudly() {
    let pool = pool();
    let error = pool
        .slot(pool.slots())
        .expect_err("an index past the last slot");
    assert_eq!(error.code(), "pool_exhausted");
    let message = error.to_string();
    assert!(message.contains("10.200.0.0/16"), "{message}");
    assert!(message.contains("256"), "{message}");
}

// ported: tests/test_ledger.py::test_pool_slot_count
#[test]
fn pool_slot_count() {
    assert_eq!(
        Pool::parse("10.200.0.0/16", 24).expect("a pool").slots(),
        256
    );
}

#[test]
fn a_full_pool_refuses_rather_than_returning_an_index_it_cannot_render() {
    // The reference answered index 256 here and refused only when it rendered the block.
    let mut ledger = ledger();
    for index in 0..256 {
        ledger.allocate(&format!("t{index}")).expect("a slot");
    }
    let error = ledger.allocate("overflow").expect_err("a full pool");
    assert_eq!(error.code(), "pool_exhausted");
    assert!(error.to_string().contains("10.200.0.0/16"), "{error}");
    assert_eq!(
        ledger.state().allocations.len(),
        256,
        "a refusal consumes no slot"
    );
}

// -- adoption verifies, never renumbers ------------------------------------- #

// ported: tests/test_ledger.py::test_verify_returns_the_recorded_cidr_on_agreement
#[test]
fn verify_returns_the_recorded_cidr_on_agreement() {
    let mut ledger = ledger();
    ledger.allocate("acme").expect("a slot");
    let recorded = ledger.cidr("acme").expect("a block");
    assert_eq!(
        ledger
            .verify("acme", Some("10.200.0.0/24"))
            .expect("an agreement"),
        recorded
    );
    // An equivalent spelling of the same block must still agree.
    assert_eq!(
        ledger
            .verify("acme", Some("10.200.0.0/255.255.255.0"))
            .expect("an agreement"),
        recorded
    );
}

// ported: tests/test_ledger.py::test_verify_raises_on_a_mismatch_and_does_not_renumber
#[test]
fn verify_raises_on_a_mismatch_and_does_not_renumber() {
    let mut ledger = ledger();
    ledger.allocate("acme").expect("a slot");
    let recorded = ledger.cidr("acme").expect("a block");

    let error = ledger
        .verify("acme", Some("10.200.99.0/24"))
        .expect_err("a mismatch");
    assert_eq!(error.code(), "subnet_conflict");
    let message = error.to_string();
    assert!(message.contains("10.200.0.0/24"), "{message}");
    assert!(message.contains("10.200.99.0/24"), "{message}");

    // The ledger is unchanged: a conflict must not resolve itself by moving.
    assert_eq!(ledger.cidr("acme").expect("a block"), recorded);
    assert_eq!(
        ledger.allocation("acme").expect("a recorded slot").index(),
        0
    );
}

// ported: tests/test_ledger.py::test_verify_raises_when_there_is_no_recorded_allocation
#[test]
fn verify_raises_when_there_is_no_recorded_allocation() {
    let ledger = ledger();
    let error = ledger
        .verify("never-allocated", Some("10.200.5.0/24"))
        .expect_err("an unrecorded subject");
    assert_eq!(error.code(), "no_allocation");
}

// ported: tests/test_ledger.py::test_verify_tolerates_a_missing_observed_value
#[test]
fn verify_tolerates_a_missing_observed_value() {
    let mut ledger = ledger();
    ledger.allocate("acme").expect("a slot");
    let recorded = ledger.cidr("acme").expect("a block");
    assert_eq!(ledger.verify("acme", None).expect("no report"), recorded);
    assert_eq!(
        ledger.verify("acme", Some("")).expect("no report"),
        recorded
    );
}

// ported: tests/test_ledger.py::test_verify_rejects_unparseable_input
#[test]
fn verify_rejects_unparseable_input() {
    let mut ledger = ledger();
    ledger.allocate("acme").expect("a slot");
    let error = ledger
        .verify("acme", Some("not-a-cidr"))
        .expect_err("garbage");
    assert_eq!(error.code(), "subnet_conflict");
}

#[test]
fn adoption_keeps_the_number_the_deployment_already_uses() {
    // Not the number the ledger would have chosen: seven, with the counter at zero.
    let mut ledger = SubnetLedger::from_state(
        pool(),
        LedgerState {
            allocations: vec![("alpha".to_owned(), 7)],
            released: Vec::new(),
            next_index: 0,
        },
    )
    .expect("a consistent state");
    assert_eq!(
        ledger
            .verify("alpha", Some("10.200.7.0/24"))
            .expect("an agreement")
            .to_string(),
        "10.200.7.0/24"
    );
    assert_eq!(ledger.allocate("beta").expect("a slot").index(), 8);
    assert_eq!(ledger.allocation("alpha").expect("a slot").index(), 7);
}

#[test]
fn adopting_an_unrecorded_deployment_records_the_reported_number() {
    let mut ledger = ledger();
    let adopted = ledger.adopt("alpha", "10.200.7.0/24").expect("an adoption");
    assert_eq!(adopted.index(), 7);
    assert_eq!(adopted.to_string(), "10.200.7.0/24");
    assert_eq!(ledger.allocation("alpha").expect("a slot").index(), 7);
    // The next allocation still clears every live number.
    assert_eq!(ledger.allocate("beta").expect("a slot").index(), 8);
}

#[test]
fn adopting_the_same_block_twice_is_idempotent() {
    let mut ledger = ledger();
    assert_eq!(
        ledger
            .adopt("alpha", "10.200.7.0/24")
            .expect("an adoption")
            .index(),
        7
    );
    assert_eq!(
        ledger
            .adopt("alpha", "10.200.7.0/24")
            .expect("the same adoption")
            .index(),
        7
    );
    assert_eq!(ledger.state().allocations.len(), 1);
}

#[test]
fn an_adoption_refuses_every_way_it_can_be_wrong() {
    let mut ledger = ledger();
    ledger.allocate("alpha").expect("a slot");

    // The reported block is not readable at all.
    assert_eq!(
        ledger
            .adopt("beta", "not-a-cidr")
            .expect_err("garbage")
            .code(),
        "invalid_cidr"
    );
    // It is a block, but not a slot of this pool.
    assert_eq!(
        ledger
            .adopt("beta", "10.201.0.0/24")
            .expect_err("outside")
            .code(),
        "observed_not_in_pool"
    );
    assert_eq!(
        ledger
            .adopt("beta", "10.200.0.0/25")
            .expect_err("wrong size")
            .code(),
        "observed_not_in_pool"
    );
    // It is alpha's slot.
    assert_eq!(
        ledger
            .adopt("beta", "10.200.0.0/24")
            .expect_err("taken")
            .code(),
        "slot_taken"
    );
    // alpha already holds a different one.
    assert_eq!(
        ledger
            .adopt("alpha", "10.200.1.0/24")
            .expect_err("conflict")
            .code(),
        "subnet_conflict"
    );

    // A released slot cannot be adopted back into service.
    ledger.release("alpha").expect("a release record");
    assert_eq!(
        ledger
            .adopt("beta", "10.200.0.0/24")
            .expect_err("burned")
            .code(),
        "slot_burned"
    );
    assert!(
        ledger
            .released_by(0)
            .is_some_and(|subject| subject == "alpha"),
        "the release record names the holder"
    );
}

// -- state as data ---------------------------------------------------------- #

#[test]
fn the_state_survives_a_round_trip() {
    let mut ledger = ledger();
    ledger.allocate("acme").expect("a slot");
    ledger.allocate("beta").expect("a slot");
    ledger.release("beta").expect("a release record");

    let rows = ledger.state();
    let rebuilt = SubnetLedger::from_state(pool(), rows.clone()).expect("a consistent state");
    assert_eq!(rebuilt.state(), rows);
    assert_eq!(rebuilt.to_string(), ledger.to_string());
}

#[test]
fn an_absent_state_is_an_empty_ledger() {
    let rebuilt = SubnetLedger::from_state(pool(), LedgerState::default()).expect("an empty state");
    assert_eq!(rebuilt.state(), LedgerState::default());
    let mut rebuilt = rebuilt;
    assert_eq!(rebuilt.allocate("first").expect("a slot").index(), 0);
}

#[test]
fn a_state_that_contradicts_itself_is_refused() {
    let fault = |state: LedgerState| match SubnetLedger::from_state(pool(), state) {
        Ok(_) => panic!("a contradictory state was accepted"),
        Err(error) => error,
    };
    let error = fault(LedgerState {
        allocations: vec![("alpha".to_owned(), 300)],
        released: Vec::new(),
        next_index: 0,
    });
    assert_eq!(error.code(), "allocation_outside_pool");
    match error {
        Refusal::StateFault { fault, .. } => {
            assert!(matches!(fault, StateFault::AllocationOutsidePool { .. }));
        }
        other => panic!("expected a state fault, got {other:?}"),
    }
}

// -- the uid ledger --------------------------------------------------------- #

// ported: tests/test_ledger.py::test_uid_ledger_allocates_deterministic_uids
#[test]
fn uid_ledger_allocates_deterministic_uids() {
    let mut ledger = uid_ledger();
    let first = ledger.allocate("alpha").expect("an account");
    let second = ledger.allocate("beta").expect("an account");
    assert_eq!((first.uid(), first.gid()), (20000, 20000));
    assert_eq!((second.uid(), second.gid()), (20001, 20001));
    let again = ledger.allocate("alpha").expect("the same account");
    assert_eq!((again.uid(), again.gid()), (20000, 20000));
    assert_eq!(ledger.uid_of("alpha"), Some(20000));
    assert_eq!(ledger.gid_of("alpha"), Some(20000));
    assert_eq!(ledger.uid_of("unknown"), None);
}

// ported: tests/test_ledger.py::test_uid_ledger_persists_across_restarts
#[test]
fn uid_ledger_persists_across_restarts() {
    let pool = UidPool::new(25000, 40000).expect("a pool");
    let mut first = UidLedger::new(pool);
    first.allocate("acme").expect("an account");
    first.allocate("corp").expect("an account");

    let mut second = UidLedger::from_state(pool, first.state()).expect("a consistent state");
    assert_eq!(second.uid_of("acme"), Some(25000));
    assert_eq!(second.uid_of("corp"), Some(25001));
    assert_eq!(second.allocate("newcorp").expect("an account").uid(), 25002);
}

// ported: tests/test_ledger.py::test_uid_ledger_verify_detects_mismatch
#[test]
fn uid_ledger_verify_detects_mismatch() {
    let mut ledger = uid_ledger();
    ledger.allocate("acme").expect("an account");
    assert_eq!(
        ledger.verify("acme", Some(20000)).expect("an agreement"),
        20000
    );
    let error = ledger.verify("acme", Some(20999)).expect_err("a mismatch");
    assert_eq!(error.code(), "account_conflict");
    let message = error.to_string();
    assert!(message.contains("20000"), "{message}");
    assert!(message.contains("20999"), "{message}");
}

// ported: tests/test_ledger.py::test_uid_ledger_exhaustion
#[test]
fn uid_ledger_exhaustion() {
    let mut ledger = UidLedger::new(UidPool::new(20000, 2).expect("a pool of two"));
    ledger.allocate("a").expect("an account");
    ledger.allocate("b").expect("an account");
    let error = ledger.allocate("c").expect_err("a full pool");
    assert_eq!(error.code(), "account_pool_exhausted");
    assert!(error.to_string().contains("20000..=20001"), "{error}");
    assert!(error.to_string().contains("2 slots"), "{error}");
    // The refusals consume nothing: both numbers are still held by their subjects.
    assert_eq!(ledger.uid_of("a"), Some(20000));
    assert_eq!(ledger.uid_of("b"), Some(20001));
}

#[test]
fn a_full_uid_pool_after_a_release_stays_full() {
    let mut ledger = UidLedger::new(UidPool::new(20000, 2).expect("a pool of two"));
    ledger.allocate("a").expect("an account");
    ledger.release("a").expect("a release record");
    assert_eq!(ledger.allocate("c").expect("an account").uid(), 20001);
    assert_eq!(
        ledger.allocate("d").expect_err("a full pool").code(),
        "account_pool_exhausted",
        "a release does not make room"
    );
}

#[test]
fn a_uid_release_burns_the_number_and_a_reported_one_must_agree() {
    let mut ledger = uid_ledger();
    ledger.allocate("acme").expect("an account");
    ledger.release("acme").expect("a release record");
    assert!(ledger.is_released(20000));
    assert_eq!(ledger.released_by(20000), Some("acme"));
    assert_eq!(
        ledger.verify("acme", None).expect_err("no record").code(),
        "no_allocation"
    );

    // Adoption of a burnt uid is refused: the pair was used.
    let error = ledger.adopt("other", 20000).expect_err("a burnt uid");
    assert_eq!(error.code(), "uid_burned");

    // Adoption of a uid that is still free records it, keeping the reported number.
    let adopted = ledger.adopt("other", 25000).expect("an adoption");
    assert_eq!(adopted.uid(), 25000);
    assert_eq!(ledger.uid_of("other"), Some(25000));
    assert_eq!(
        ledger.adopt("third", 25000).expect_err("taken").code(),
        "uid_taken"
    );
    assert_eq!(
        ledger.adopt("other", 25001).expect_err("conflict").code(),
        "account_conflict"
    );
    assert_eq!(
        ledger.adopt("fourth", 19999).expect_err("outside").code(),
        "observed_not_in_pool"
    );
}

#[test]
fn a_reported_uid_of_zero_is_a_report_rather_than_an_absence() {
    // The reference read the number as truthy, so zero meant "nothing reported".
    let mut ledger = uid_ledger();
    ledger.allocate("acme").expect("an account");
    assert_eq!(
        ledger
            .verify("acme", Some(0))
            .expect_err("a mismatch")
            .code(),
        "account_conflict"
    );
}

#[test]
fn a_uid_pool_runs_out_at_its_last_number_and_names_itself() {
    let pool = UidPool::new(20000, 3).expect("a pool");
    assert_eq!(pool.first_uid(), 20000);
    assert_eq!(pool.last_uid(), 20002);
    assert_eq!(pool.slots(), 3);
    let error = pool.uid(3).expect_err("one past the last uid");
    assert_eq!(error.code(), "account_pool_exhausted");
    assert_eq!(pool.index_of(20002), Some(2));
    assert_eq!(pool.index_of(20003), None);
    assert_eq!(pool.index_of(19999), None);
}
