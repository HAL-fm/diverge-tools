//! A notice is built from the allow list and from nothing else.
//!
//! The record below carries a target, a person-facing note and an internal trace id. Only the first
//! two ever reach a notice, and the test says so by looking for the trace id in the rendered text:
//! a field nobody allow-listed is not trimmed, escaped or masked on the way out, it is never read.

use disposition_dlq::{
    AllowList, DeadLetter, DeadLetters, MemoryStore, NoticeBody, Reason, Refusal,
};

fn reason() -> Reason {
    Reason::detailed(
        "upstream_timeout",
        "the payment service did not answer within 30s",
    )
    .expect("a coded reason")
}

fn record() -> DeadLetter {
    DeadLetter::landed(
        "out-1",
        "out-1",
        reason(),
        "2026-12-26T10:00:00Z",
        [
            ("customer.note", "the receipt never arrived"),
            ("internal.trace", "tr-9f2a"),
            ("target", "payments"),
        ],
    )
    .expect("a record")
}

fn code<T>(result: Result<T, Refusal>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(refusal) => refusal.code(),
    }
}

#[test]
fn a_notice_carries_the_allow_listed_fields_in_the_allow_list_order() {
    let allow = AllowList::new(["target", "customer.note"]).expect("an allow list");
    let notice = record().notice(&allow).expect("a notice");

    assert_eq!(
        notice
            .lines()
            .iter()
            .map(|line| line.name().to_owned())
            .collect::<Vec<String>>(),
        vec!["target".to_owned(), "customer.note".to_owned()]
    );
    assert_eq!(
        notice.text(),
        "target: payments\ncustomer.note: the receipt never arrived"
    );
    // The declaration order decides, not the alphabetical order of the map.
    let reversed = AllowList::new(["customer.note", "target"]).expect("an allow list");
    assert_eq!(
        record().notice(&reversed).expect("a notice").text(),
        "customer.note: the receipt never arrived\ntarget: payments"
    );
}

#[test]
fn a_field_outside_the_allow_list_never_reaches_the_notice() {
    let allow = AllowList::new(["target"]).expect("an allow list");
    let notice = record().notice(&allow).expect("a notice");

    assert_eq!(notice.lines().len(), 1);
    assert_eq!(notice.get("internal.trace"), None);
    let text = notice.text();
    assert!(
        !text.contains("tr-9f2a"),
        "an internal field reached the notice: {text}"
    );
    assert!(!text.contains("internal"), "{text}");
}

#[test]
fn a_shorter_allow_list_produces_a_shorter_notice_from_the_same_record() {
    let wide = AllowList::new(["target", "customer.note"]).expect("an allow list");
    let narrow = AllowList::new(["target"]).expect("an allow list");
    let record = record();
    let wide = record.notice(&wide).expect("a notice");
    let narrow = record.notice(&narrow).expect("a notice");
    assert_eq!(wide.lines().len(), 2);
    assert_eq!(narrow.lines().len(), 1);
    assert_eq!(narrow.text(), "target: payments");
}

#[test]
fn a_notice_through_the_surface_is_the_same_notice() {
    let letters = DeadLetters::new(MemoryStore::new());
    letters.land(record()).expect("the outcome lands");
    let allow = AllowList::new(["target"]).expect("an allow list");
    let notice: NoticeBody = letters.notice("out-1", &allow).expect("a notice");
    assert_eq!(notice, record().notice(&allow).expect("a notice"));
    assert_eq!(notice.text(), "target: payments");
}

#[test]
fn a_retry_says_what_the_original_said() {
    let letters = DeadLetters::new(MemoryStore::new());
    letters.land(record()).expect("the outcome lands");
    let retry = letters
        .requeue("out-1", "2026-12-26T11:00:00Z")
        .expect("another attempt");
    let allow = AllowList::new(["target", "customer.note"]).expect("an allow list");
    assert_eq!(
        retry.notice(&allow).expect("a notice"),
        record().notice(&allow).expect("a notice")
    );
}

#[test]
fn a_notice_with_none_of_the_allow_listed_fields_is_refused() {
    let allow = AllowList::new(["resolution", "assignee"]).expect("an allow list");
    let notice = record().notice(&allow);
    match notice {
        Ok(notice) => panic!("an empty notice was built: {notice:?}"),
        Err(refusal) => assert_eq!(refusal.code(), "empty_notice"),
    }
}

#[test]
fn an_allow_list_that_names_nothing_is_refused() {
    let empty: [&str; 0] = [];
    match AllowList::new(empty) {
        Ok(allow) => panic!("an empty allow list was accepted: {allow:?}"),
        Err(refusal) => assert_eq!(refusal.code(), "empty_allowance"),
    }
}

#[test]
fn an_allow_list_naming_a_field_twice_is_refused() {
    match AllowList::new(["target", "target"]) {
        Ok(allow) => panic!("a repeated allowance was accepted: {allow:?}"),
        Err(refusal) => {
            assert_eq!(refusal.code(), "duplicate_allowance");
            assert_eq!(refusal, Refusal::DuplicateAllowance("target".to_owned()));
        }
    }
}

#[test]
fn an_allow_list_naming_something_that_is_not_a_field_name_is_refused() {
    for name in ["", "Target", "internal trace", "2 target"] {
        assert_eq!(
            code(AllowList::new([name])),
            if name.trim().is_empty() {
                "empty_field"
            } else {
                "invalid_name"
            },
            "{name:?}"
        );
    }
}

#[test]
fn the_allow_list_answers_what_it_allows() {
    let allow = AllowList::new(["target", "customer.note"]).expect("an allow list");
    assert_eq!(allow.len(), 2);
    assert!(!allow.is_empty());
    assert!(allow.accepts("target"));
    assert!(allow.accepts("customer.note"));
    assert!(!allow.accepts("internal.trace"));
    assert_eq!(allow.names().to_vec(), vec!["target", "customer.note"]);
}
