//! The transfer: what moves, what is refused, and what conserves.
//!
//! The first three tests are the reference's, from `tests/test_fungibility.py`; the rest answer the
//! gotchas the story names. Each ported test says what it covers:
//!
//! | source test | covers |
//! |---|---|
//! | `test_transfer_conserves` | a transfer debits the sender and leaves the input holdings alone |
//! | `test_overdraw_refused` | a transfer larger than the holding is refused as insufficient |
//! | `test_zero_transfer_refused` | a zero quantity is refused |

use revision_identity::{Holdings, transfer};

const KEY: &str = "eb7e280426b953e897ca99fe87b1dc7fe768bd467e67f9f91e9a5caa669b030c";

fn ledger() -> Holdings {
    Holdings::new()
        .with("sender", KEY, 3)
        .with("receiver", KEY, 0)
}

// ported: tests/test_fungibility.py (a transfer debits the sender and leaves the input alone)
#[test]
fn transfer_conserves() {
    let book = Holdings::new().with("sender", KEY, 3);
    let applied = transfer(&book, "sender", "receiver", KEY, 2).expect("enough is held");
    assert_eq!(applied.holdings().held("sender", KEY), 1);
    assert_eq!(book.held("sender", KEY), 3, "the input was not touched");
}

// ported: tests/test_fungibility.py (an overdraw is refused as insufficient)
#[test]
fn overdraw_refused() {
    let book = Holdings::new().with("sender", KEY, 1);
    let error = transfer(&book, "sender", "receiver", KEY, 2).expect_err("one is less than two");
    assert_eq!(error.code(), "insufficient_holding");
}

// ported: tests/test_fungibility.py (a zero quantity is refused)
#[test]
fn zero_transfer_refused() {
    let book = Holdings::new().with("sender", KEY, 1);
    let error = transfer(&book, "sender", "receiver", KEY, 0).expect_err("zero moves nothing");
    assert_eq!(error.code(), "transfer_quantity");
}

#[test]
fn a_negative_quantity_is_refused() {
    let book = Holdings::new().with("sender", KEY, 1);
    let error = transfer(&book, "sender", "receiver", KEY, -1).expect_err("a negative quantity");
    assert_eq!(error.code(), "transfer_quantity");
}

// --------------------------------------------------------------------------- #
// Gotcha 1: the credit
// --------------------------------------------------------------------------- #

#[test]
fn the_receiver_is_credited() {
    let applied = transfer(&ledger(), "sender", "receiver", KEY, 2).expect("enough is held");
    assert_eq!(applied.sender().before(), 3);
    assert_eq!(applied.sender().after(), 1);
    assert_eq!(applied.sender().delta(), -2);
    assert_eq!(applied.receiver().before(), 0);
    assert_eq!(applied.receiver().after(), 2);
    assert_eq!(applied.receiver().delta(), 2);
    assert_eq!(applied.quantity(), 2);
    assert_eq!(applied.holdings().held("receiver", KEY), 2);
}

#[test]
fn the_total_is_conserved() {
    // A receiver that already holds some is credited in place rather than reset or duplicated.
    let book = Holdings::new()
        .with("sender", KEY, 5)
        .with("receiver", KEY, 2)
        .with("bystander", KEY, 4)
        .with("sender", "other", 9);
    let before = book.total().expect("a small total");
    let applied = transfer(&book, "sender", "receiver", KEY, 5).expect("enough is held");
    let after = applied.holdings().total().expect("a small total");
    assert_eq!(before, after);
    assert_eq!(applied.holdings().held("receiver", KEY), 7);
    assert_eq!(applied.holdings().held("sender", KEY), 0);
    assert_eq!(applied.holdings().held("bystander", KEY), 4);
    assert_eq!(applied.holdings().held("sender", "other"), 9);
    // Conservation stated over the two sides alone, which holds whether or not they share a ledger.
    assert_eq!(
        applied.sender().before() - applied.sender().after(),
        applied.receiver().after() - applied.receiver().before()
    );
    assert_eq!(
        applied.sender().before() + applied.receiver().before(),
        applied.sender().after() + applied.receiver().after()
    );
}

#[test]
fn a_transfer_to_the_same_holder_is_refused() {
    let error =
        transfer(&ledger(), "sender", "sender", KEY, 1).expect_err("a transfer needs two holders");
    assert_eq!(error.code(), "same_holder");
}

#[test]
fn spending_the_last_unit_keeps_the_row_at_zero() {
    let applied = transfer(&ledger(), "sender", "receiver", KEY, 3).expect("exactly enough");
    assert_eq!(applied.holdings().held("sender", KEY), 0);
    assert_eq!(applied.holdings().len(), 2, "both rows are still there");
}

#[test]
fn a_missing_row_is_zero_held() {
    let book = ledger();
    let error = transfer(&book, "stranger", "receiver", KEY, 1)
        .expect_err("a holder with no row holds nothing");
    assert_eq!(error.code(), "insufficient_holding");
    assert_eq!(book.held("stranger", KEY), 0);
}

// --------------------------------------------------------------------------- #
// Gotcha 3: a corrupt stored quantity
// --------------------------------------------------------------------------- #

#[test]
fn a_negative_stored_quantity_is_refused() {
    let book = Holdings::new()
        .with("sender", KEY, 3)
        .with("corrupt", KEY, -5);
    let error = transfer(&book, "sender", "receiver", KEY, 1)
        .expect_err("a negative row is refused before any arithmetic");
    assert_eq!(error.code(), "negative_holding");
    match error {
        revision_identity::Error::NegativeHolding {
            holder,
            key,
            balance,
        } => {
            assert_eq!(holder, "corrupt");
            assert_eq!(key, KEY);
            assert_eq!(balance, -5);
        }
        other => panic!("a negative holding, not {other:?}"),
    }
    // Refused before the sender was read, so the ledger is still what it was.
    assert_eq!(book.held("sender", KEY), 3);
}

// --------------------------------------------------------------------------- #
// Gotcha 6: checked arithmetic
// --------------------------------------------------------------------------- #

#[test]
fn a_credit_that_would_overflow_is_refused() {
    let book = Holdings::new()
        .with("sender", KEY, 5)
        .with("receiver", KEY, i64::MAX);
    let error = transfer(&book, "sender", "receiver", KEY, 5)
        .expect_err("the credit would leave the signed range");
    assert_eq!(error.code(), "quantity_overflow");
    assert_eq!(
        book.held("receiver", KEY),
        i64::MAX,
        "the row was not wrapped"
    );
}

#[test]
fn a_total_that_would_overflow_is_refused() {
    let book = Holdings::new().with("a", KEY, i64::MAX).with("b", KEY, 1);
    let error = book.total().expect_err("the sum leaves the signed range");
    assert_eq!(error.code(), "total_overflow");
}

// --------------------------------------------------------------------------- #
// Determinism
// --------------------------------------------------------------------------- #

#[test]
fn rows_come_back_in_key_order() {
    let book = Holdings::new()
        .with("b", "z-key", 1)
        .with("a", "z-key", 1)
        .with("a", "a-key", 1)
        .with("c", "a-key", 1);
    let order: Vec<(&str, &str, i64)> = book.rows().collect();
    assert_eq!(
        order,
        vec![
            ("a", "a-key", 1),
            ("a", "z-key", 1),
            ("b", "z-key", 1),
            ("c", "a-key", 1),
        ]
    );
    assert_eq!(book.len(), 4);
    assert!(!book.is_empty());
    assert!(Holdings::new().is_empty());
}

#[test]
fn the_order_does_not_depend_on_how_the_ledger_was_assembled() {
    let one = Holdings::new()
        .with("a", "k", 1)
        .with("b", "k", 2)
        .with("c", "k", 3);
    let other = Holdings::new()
        .with("c", "k", 3)
        .with("b", "k", 2)
        .with("a", "k", 1);
    assert_eq!(one, other);
    assert_eq!(
        one.rows().map(|row| row.0).collect::<Vec<_>>(),
        other.rows().map(|row| row.0).collect::<Vec<_>>()
    );

    // And the same refusal whichever way round the corrupt rows arrived.
    let first = Holdings::new().with("z", KEY, -1).with("a", KEY, -2);
    let second = Holdings::new().with("a", KEY, -2).with("z", KEY, -1);
    let one = transfer(&first, "sender", "receiver", KEY, 1).expect_err("a negative row");
    let other = transfer(&second, "sender", "receiver", KEY, 1).expect_err("a negative row");
    assert_eq!(one, other);
}
