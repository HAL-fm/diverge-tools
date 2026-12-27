//! The classification rule, tested in both directions and at its tie-break.
//!
//! Ported from the reference's `tests/test_fanout.py::TestClassify`. The rule is short enough to
//! state in one table, and every row of that table is a test here: a declaration wins, a marker
//! infers transient, and anything else is permanent.

use fanout_ledger::{Class, Failure, Markers, Refusal};

/// The vocabulary the reference ships, used here as a caller-supplied table and nothing more: the
/// crate has no list of its own.
fn markers() -> Markers {
    Markers::new([
        "timeout",
        "timed out",
        "connection",
        "temporarily",
        "503",
        "502",
        "429",
    ])
    .expect("a marker table")
}

fn class(markers: &Markers, failure: Failure) -> Class {
    markers.classify(&failure).class()
}

fn code<T>(result: Result<T, Refusal>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(refusal) => refusal.code(),
    }
}

// ported: tests/test_fanout.py::TestClassify::test_explicit_transient
#[test]
fn a_declared_transient_failure_is_transient() {
    let classification = markers().classify(&Failure::transient("503"));
    assert_eq!(classification.class(), Class::Transient);
    assert_eq!(
        classification.matched(),
        None,
        "a declaration did not need a marker"
    );
}

// ported: tests/test_fanout.py::TestClassify::test_explicit_permanent
#[test]
fn a_declared_permanent_failure_is_permanent() {
    let classification = markers().classify(&Failure::permanent("bad token"));
    assert_eq!(classification.class(), Class::Permanent);
    assert_eq!(classification.matched(), None);
}

// ported: tests/test_fanout.py::TestClassify::test_transient_markers_infer_transient
#[test]
fn a_marker_makes_an_unclassified_failure_transient() {
    for detail in ["connection reset", "upstream timed out", "503"] {
        let classification = markers().classify(&Failure::unclassified(detail));
        assert_eq!(
            classification.class(),
            Class::Transient,
            "{detail:?} should be transient"
        );
        assert!(
            classification.matched().is_some(),
            "{detail:?} was decided by a marker"
        );
    }
}

// ported: tests/test_fanout.py::TestClassify::test_everything_else_is_permanent
#[test]
fn an_unclassified_failure_no_marker_names_is_permanent() {
    for detail in [
        "401 unauthorized",
        "validation failed",
        "community not found",
        "",
    ] {
        let classification = markers().classify(&Failure::unclassified(detail));
        assert_eq!(
            classification.class(),
            Class::Permanent,
            "{detail:?} should be permanent"
        );
        assert_eq!(classification.matched(), None);
    }
}

/// A declaration beats the text, in both directions: the caller that knows its own fault wins over
/// its own vocabulary.
#[test]
fn a_declaration_beats_a_matching_marker_in_both_directions() {
    let transient_text = Failure::permanent("connection reset");
    assert_eq!(
        class(&markers(), transient_text),
        Class::Permanent,
        "a declared permanent failure is not retried because its text says connection"
    );

    let permanent_text = Failure::transient("401 unauthorized");
    assert_eq!(
        class(&markers(), permanent_text),
        Class::Transient,
        "a declared transient failure is retried because the writer said so"
    );
}

/// When several markers match, the recorded reason is the first in the caller's order, and the
/// class is transient either way. The order decides the reason, never the answer.
#[test]
fn several_matching_markers_record_the_first_in_the_callers_order() {
    let detail = "connection timed out 503";
    let first = Markers::new(["timed out", "connection", "503"]).expect("a marker table");
    let second = Markers::new(["503", "connection", "timed out"]).expect("a marker table");

    let from_first = first.classify(&Failure::unclassified(detail));
    let from_second = second.classify(&Failure::unclassified(detail));

    assert_eq!(from_first.matched(), Some("timed out"));
    assert_eq!(from_second.matched(), Some("503"));
    assert_eq!(
        from_first.class(),
        from_second.class(),
        "which marker was named cannot change the class"
    );
    assert_eq!(from_first.class(), Class::Transient);
}

/// The comparison is case-insensitive on both sides, and a marker is a substring rather than a
/// word, which is what lets a caller list "503" and match "upstream answered 503".
#[test]
fn matching_is_case_insensitive_and_a_substring() {
    let table = Markers::new(["Timed Out"]).expect("a marker table is lowercased");
    assert_eq!(table.as_slice(), ["timed out".to_owned()]);

    let classification = table.classify(&Failure::unclassified("Upstream TIMED OUT after 30s"));
    assert_eq!(classification.class(), Class::Transient);
    assert_eq!(classification.matched(), Some("timed out"));

    let digits = Markers::new(["503"]).expect("a marker table");
    assert_eq!(
        class(&digits, Failure::unclassified("the target answered 503")),
        Class::Transient
    );
    assert_eq!(
        class(&digits, Failure::unclassified("the target answered 5030")),
        Class::Transient,
        "a marker is a substring, not a word: the caller chooses the string it wants"
    );
}

/// An empty table is legitimate and says: nothing is inferred, so only a declaration is retried.
#[test]
fn an_empty_marker_table_infers_nothing() {
    let table = Markers::new(Vec::<String>::new()).expect("an empty table");
    for detail in [
        "connection reset",
        "503",
        "upstream timed out",
        "401 unauthorized",
    ] {
        let classification = table.classify(&Failure::unclassified(detail));
        assert_eq!(classification.class(), Class::Permanent, "{detail:?}");
        assert_eq!(classification.matched(), None);
    }
    assert_eq!(
        class(&table, Failure::transient("connection reset")),
        Class::Transient,
        "a declaration still counts when the table is empty"
    );
}

/// A marker that could never match is refused at construction rather than living on as a rule that
/// silently does nothing.
#[test]
fn unusable_markers_are_refused() {
    assert_eq!(code(Markers::new([""])), "empty_marker");
    assert_eq!(code(Markers::new(["   "])), "empty_marker");
    assert_eq!(code(Markers::new([" timeout"])), "invalid_marker");
    assert_eq!(code(Markers::new(["timeout "])), "invalid_marker");
    assert_eq!(code(Markers::new(["time\tout"])), "invalid_marker");
    assert_eq!(code(Markers::new(["caf\u{e9}"])), "invalid_marker");
    assert_eq!(code(Markers::new(["x".repeat(64)])), "invalid_marker");
    assert_eq!(
        code(Markers::new(["Timeout", "timeout"])),
        "duplicate_marker",
        "two markers that fold to the same string would make the named reason ambiguous"
    );
}

/// The marker list is the caller's, so two callers with different vocabularies reach different
/// answers about the same text. No vocabulary is baked into the crate.
#[test]
fn the_vocabulary_comes_from_the_caller() {
    let detail = "the queue is full";
    assert_eq!(
        class(&markers(), Failure::unclassified(detail)),
        Class::Permanent
    );
    let other = Markers::new(["queue is full"]).expect("a marker table");
    assert_eq!(
        class(&other, Failure::unclassified(detail)),
        Class::Transient
    );
}

/// A classification prints its reason, and the reason distinguishes a declaration from a match.
#[test]
fn a_classification_says_why() {
    let declared = markers().classify(&Failure::transient("connection reset"));
    assert_eq!(declared.to_string(), "transient: declared by the writer");

    let matched = markers().classify(&Failure::unclassified("connection reset"));
    assert_eq!(
        matched.to_string(),
        "transient: matched marker \"connection\""
    );

    let unclassified = markers().classify(&Failure::unclassified("401 unauthorized"));
    assert_eq!(unclassified.to_string(), "permanent: nothing classified it");
}
