//! Order independence, proved by enumeration rather than asserted in prose.
//!
//! The rule this file defends: **every list the crate returns, and every refusal it chooses, is a
//! function of the set of values it was handed and never of the order they arrived in.** Rows come
//! from a table scan, a directory listing or a merge of two stores; nothing downstream may be able
//! to tell which.
//!
//! One thing is *not* order independent, and is stated here rather than left to be discovered: the
//! number a sequence of `allocate` calls hands out follows the calls, because the calls are the whole
//! of the input. What this file proves is that the *state and the refusals* built from that state do
//! not depend on how it is read back.
//!
//! The proof is exhaustive over the small states these tests use: every permutation of the rows is
//! built into a ledger, and the results are compared to each other. A reader that returned the first
//! fault it met would fail on the second permutation.

use std::collections::BTreeSet;

use append_only_ledger::{LedgerState, Pool, SubnetLedger, UidLedger, UidPool};

/// Every permutation of a short list, by insertion: each element is removed, placed next, and put
/// back afterwards.
fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    fn walk<T: Clone>(prefix: &mut Vec<T>, rest: &mut Vec<T>, out: &mut Vec<Vec<T>>) {
        if rest.is_empty() {
            out.push(prefix.clone());
            return;
        }
        for index in 0..rest.len() {
            let item = rest.remove(index);
            prefix.push(item.clone());
            walk(prefix, rest, out);
            prefix.pop();
            rest.insert(index, item);
        }
    }

    let mut out = Vec::new();
    let mut prefix = Vec::new();
    let mut rest = items.to_vec();
    walk(&mut prefix, &mut rest, &mut out);
    out
}

fn pool() -> Pool {
    Pool::parse("10.200.0.0/16", 24).expect("the reference's pool")
}

#[test]
fn the_permutation_helper_is_exhaustive() {
    // A wrong helper would make every test below vacuous, so the helper is tested first.
    let all = permutations(&["a", "b", "c"]);
    assert_eq!(all.len(), 6);
    let distinct: BTreeSet<Vec<&str>> = all.iter().cloned().collect();
    assert_eq!(distinct.len(), 6);
    assert!(all.contains(&vec!["a", "b", "c"]));
    assert!(all.contains(&vec!["c", "b", "a"]));
    assert_eq!(permutations(&["a", "b", "c", "d"]).len(), 24);
    assert_eq!(permutations(&["a"]).len(), 1);
    assert_eq!(permutations::<&str>(&[]).len(), 1);
}

#[test]
fn the_state_and_every_rendering_are_independent_of_row_order() {
    let allocations = vec![
        ("gamma".to_owned(), 2u32),
        ("alpha".to_owned(), 0),
        ("delta".to_owned(), 3),
        ("beta".to_owned(), 1),
    ];
    let released = vec![(7u32, "omega".to_owned()), (5, "zeta".to_owned())];

    let mut rendered: Option<String> = None;
    let mut state: Option<LedgerState> = None;
    let mut checked = 0;
    for rows in permutations(&allocations) {
        for burns in permutations(&released) {
            let ledger = SubnetLedger::from_state(
                pool(),
                LedgerState {
                    allocations: rows.clone(),
                    released: burns.clone(),
                    next_index: 8,
                },
            )
            .expect("a consistent state");

            match &state {
                None => state = Some(ledger.state()),
                Some(expected) => assert_eq!(expected, &ledger.state(), "the state moved"),
            }
            let line = ledger.to_string();
            match &rendered {
                None => rendered = Some(line),
                Some(expected) => assert_eq!(expected, &line, "the rendering moved with the rows"),
            }
            // The rows themselves: subjects in byte order, numbers ascending.
            let subjects: Vec<&str> = ledger.allocations().map(|(subject, _)| subject).collect();
            assert_eq!(subjects, ["alpha", "beta", "delta", "gamma"]);
            let burned: Vec<u32> = ledger.releases().map(|burn| burn.index()).collect();
            assert_eq!(burned, [5, 7]);
            checked += 1;
        }
    }
    assert_eq!(
        checked,
        24 * 2,
        "every arrangement of both row lists was built"
    );
    let state = state.expect("a state");
    assert_eq!(state.allocations.len(), 4);
    assert_eq!(state.released.len(), 2);
    assert_eq!(state.next_index, 8);
}

#[test]
fn allocations_answer_in_subject_order_whatever_order_they_were_made_in() {
    let mut ledger = SubnetLedger::new(pool());
    for subject in ["zulu", "alpha", "mike"] {
        ledger.allocate(subject).expect("a slot");
    }
    let subjects: Vec<&str> = ledger.allocations().map(|(subject, _)| subject).collect();
    assert_eq!(
        subjects,
        ["alpha", "mike", "zulu"],
        "arrival order reached a list"
    );
    assert!(ledger.to_string().contains("alpha=1"), "{}", ledger);
}

#[test]
fn the_refusal_for_a_state_with_several_faults_is_identical_for_every_order() {
    // Five conditions at once, one of each kind. The stated order decides which is reported, so
    // every arrangement of the rows answers the same refusal, and it is the first class in the
    // order: a live number the pool does not issue.
    let allocations = vec![
        ("out".to_owned(), 300u32), // outside the pool
        ("twice".to_owned(), 1),    // one subject, two numbers
        ("twice".to_owned(), 2),
        ("shared".to_owned(), 4), // two subjects, one number
        ("holder".to_owned(), 4),
        ("both".to_owned(), 6), // live and released
    ];
    let released = vec![
        (6u32, "releaser".to_owned()),
        (9, "one".to_owned()),
        (9, "two".to_owned()),
    ];

    let mut first: Option<String> = None;
    let mut checked = 0;
    for rows in permutations(&allocations) {
        for burns in permutations(&released) {
            let verdict = match SubnetLedger::from_state(
                pool(),
                LedgerState {
                    allocations: rows.clone(),
                    released: burns.clone(),
                    next_index: 0,
                },
            ) {
                Ok(_) => panic!("a contradictory state was accepted"),
                Err(error) => format!("{}: {error}", error.code()),
            };
            assert!(
                verdict.starts_with("allocation_outside_pool:"),
                "the stated order was not followed: {verdict}"
            );
            // The subject named is the lowest-sorting one holding an out-of-pool number.
            assert!(verdict.contains("\"out\""), "{verdict}");
            match &first {
                None => first = Some(verdict),
                Some(expected) => assert_eq!(expected, &verdict, "the refusal moved with the rows"),
            }
            checked += 1;
        }
    }
    // Six allocation rows and three release rows: 720 arrangements of each.
    assert_eq!(checked, 720 * 6, "every arrangement was read");
}

#[test]
fn the_fault_ladder_is_answered_in_its_stated_order_as_each_fault_is_removed() {
    // The same state, read with one fault removed at a time: the answer walks the stated order.
    // (live rows, release rows, the code the state must be refused with)
    type Case = (Vec<(String, u32)>, Vec<(u32, String)>, &'static str);
    let cases: Vec<Case> = vec![
        (
            vec![
                ("out".to_owned(), 300),
                ("shared".to_owned(), 4),
                ("holder".to_owned(), 4),
            ],
            vec![(4, "shared".to_owned())],
            "allocation_outside_pool",
        ),
        (
            vec![("twice".to_owned(), 1), ("twice".to_owned(), 2)],
            Vec::new(),
            "subject_held_twice",
        ),
        (
            vec![("shared".to_owned(), 4), ("holder".to_owned(), 4)],
            Vec::new(),
            "slot_held_twice",
        ),
        (
            Vec::new(),
            vec![(9, "one".to_owned()), (9, "two".to_owned())],
            "slot_released_twice",
        ),
        (
            vec![("both".to_owned(), 6)],
            vec![(6, "releaser".to_owned())],
            "slot_live_and_released",
        ),
    ];

    for (allocations, released, expected) in cases {
        // Each case is checked in every arrangement of its own rows, so the answer cannot be the
        // gift of a lucky order.
        for rows in permutations(&allocations) {
            for burns in permutations(&released) {
                match SubnetLedger::from_state(
                    pool(),
                    LedgerState {
                        allocations: rows.clone(),
                        released: burns,
                        next_index: 0,
                    },
                ) {
                    Ok(_) => panic!("{expected}: a contradictory state was accepted"),
                    Err(error) => assert_eq!(error.code(), expected, "{error}"),
                }
            }
        }
    }
}

#[test]
fn a_fault_names_the_lowest_number_and_the_lowest_subject() {
    // Two shared numbers: the lower one is named, whichever row comes first.
    for rows in permutations(&[
        ("aa".to_owned(), 9u32),
        ("zz".to_owned(), 9),
        ("mm".to_owned(), 3),
        ("bb".to_owned(), 3),
    ]) {
        let error = match SubnetLedger::from_state(
            pool(),
            LedgerState {
                allocations: rows,
                released: Vec::new(),
                next_index: 0,
            },
        ) {
            Ok(_) => panic!("a contradictory state was accepted"),
            Err(error) => error,
        };
        assert_eq!(error.code(), "slot_held_twice");
        assert!(error.to_string().contains("3 "), "{error}");
        assert!(!error.to_string().contains(" 9 "), "{error}");
    }

    // One shared number, two subjects: the lower-sorting subject is named first.
    for rows in permutations(&[("zz".to_owned(), 3u32), ("aa".to_owned(), 3)]) {
        let error = match SubnetLedger::from_state(
            pool(),
            LedgerState {
                allocations: rows,
                released: Vec::new(),
                next_index: 0,
            },
        ) {
            Ok(_) => panic!("a contradictory state was accepted"),
            Err(error) => error,
        };
        let message = error.to_string();
        let first = message.find("\"aa\"").expect("the lower subject first");
        let second = message.find("\"zz\"").expect("the higher subject second");
        assert!(first < second, "{message}");
    }
}

#[test]
fn an_adoption_with_several_faults_answers_the_earlier_condition() {
    // The adoption order is: unreadable block, not a slot of the pool, a recorded disagreement, a
    // released slot, a held slot. Each case below carries two conditions and must answer the
    // earlier one.
    let mut ledger = SubnetLedger::new(pool());
    ledger.allocate("alpha").expect("a slot"); // slot 0
    ledger.allocate("beta").expect("a slot"); // slot 1
    ledger.release("beta").expect("a release record");

    // Unreadable and a recorded disagreement: the unreadable block wins.
    assert_eq!(
        ledger
            .adopt("alpha", "not-a-cidr")
            .expect_err("unreadable")
            .code(),
        "invalid_cidr"
    );
    // Outside the pool and another subject's slot: the pool wins, because the block names no slot.
    assert_eq!(
        ledger
            .adopt("beta", "10.201.0.0/24")
            .expect_err("outside")
            .code(),
        "observed_not_in_pool"
    );
    // A recorded disagreement over a released slot: the record wins, because the ledger's own
    // record is read before the pool's bookkeeping.
    assert_eq!(
        ledger
            .adopt("alpha", "10.200.1.0/24")
            .expect_err("conflict")
            .code(),
        "subnet_conflict"
    );
    // A released slot and a held slot cannot be one slot at once; each alone answers its own code.
    assert_eq!(
        ledger
            .adopt("gamma", "10.200.1.0/24")
            .expect_err("burned")
            .code(),
        "slot_burned"
    );
    assert_eq!(
        ledger
            .adopt("gamma", "10.200.0.0/24")
            .expect_err("taken")
            .code(),
        "slot_taken"
    );
    // Agreement is not a fault, even while other faults are present in the ledger.
    assert_eq!(
        ledger
            .adopt("alpha", "10.200.0.0/24")
            .expect("an agreement")
            .index(),
        0
    );
}

#[test]
fn the_uid_ledger_answers_the_same_way_for_every_order_of_its_rows() {
    let allocations = vec![
        ("gamma".to_owned(), 2u32),
        ("alpha".to_owned(), 0),
        ("beta".to_owned(), 1),
    ];
    let mut rendered: Option<String> = None;
    let mut checked = 0;
    for rows in permutations(&allocations) {
        let ledger = UidLedger::from_state(
            UidPool::new(20000, 40000).expect("a pool"),
            LedgerState {
                allocations: rows,
                released: vec![(5, "gone".to_owned())],
                next_index: 6,
            },
        )
        .expect("a consistent state");
        let line = ledger.to_string();
        match &rendered {
            None => rendered = Some(line),
            Some(expected) => assert_eq!(expected, &line, "the rendering moved with the rows"),
        }
        let uids: Vec<u32> = ledger.allocations().map(|(_, uid)| uid).collect();
        assert_eq!(uids, [20000, 20001, 20002], "arrival order reached a list");
        checked += 1;
    }
    assert_eq!(checked, 6);
    assert!(
        rendered.expect("a rendering").contains("5=gone"),
        "the release record is rendered"
    );
}

#[test]
fn the_next_number_is_the_same_however_the_state_was_ordered() {
    // The counter is lifted past every number the state knows about, so a state read in any order
    // yields the same next allocation.
    let allocations = vec![
        ("a".to_owned(), 4u32),
        ("b".to_owned(), 9),
        ("c".to_owned(), 1),
    ];
    let released = vec![(6u32, "gone".to_owned())];
    let mut answers: BTreeSet<u32> = BTreeSet::new();
    for rows in permutations(&allocations) {
        for burns in permutations(&released) {
            let mut ledger = SubnetLedger::from_state(
                pool(),
                LedgerState {
                    allocations: rows.clone(),
                    released: burns,
                    next_index: 0,
                },
            )
            .expect("a consistent state");
            answers.insert(ledger.allocate("fresh").expect("a slot").index());
        }
    }
    assert_eq!(answers, BTreeSet::from([10]), "the next number moved");
}
