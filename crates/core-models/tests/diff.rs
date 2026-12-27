//! The measured diff vectors: which lists keep the caller's order, which are sorted, and which
//! flags read the top-level name.

mod support;

use core_models::{StateTransitionDiff, Value};
use support::{object, text_map};

#[test]
fn a_created_content_lists_its_names_in_the_order_it_carries_them() {
    let current = object(vec![
        ("z", Value::Int(1)),
        ("a", Value::Int(2)),
        ("m", Value::Int(3)),
    ]);
    let diff = StateTransitionDiff::compute(None, Some(&current));
    assert!(diff.is_created);
    assert_eq!(diff.added_keys, vec!["z", "a", "m"]);
    assert!(diff.modified_keys.is_empty());
    assert!(diff.removed_keys.is_empty());
    // No top-level `spec` in the content, so the flag is false.
    assert!(!diff.spec_changed);
    assert!(!diff.signature_changed);
}

#[test]
fn a_deleted_content_lists_its_names_in_the_order_it_carries_them() {
    let previous = object(vec![
        ("z", Value::Int(1)),
        ("a", Value::Int(2)),
        ("m", Value::Int(3)),
    ]);
    let diff = StateTransitionDiff::compute(Some(&previous), None);
    assert!(diff.is_deleted);
    assert_eq!(diff.removed_keys, vec!["z", "a", "m"]);
    assert!(!diff.spec_changed);
}

#[test]
fn an_updated_content_sorts_added_modified_and_removed() {
    let previous = object(vec![
        ("c", Value::Int(1)),
        ("b", Value::Int(1)),
        ("a", Value::Int(1)),
    ]);
    let current = object(vec![
        ("b", Value::Int(2)),
        ("c", Value::Int(1)),
        ("f", Value::Int(1)),
        ("e", Value::Int(1)),
    ]);
    let diff = StateTransitionDiff::compute(Some(&previous), Some(&current));
    assert!(diff.is_updated);
    assert_eq!(diff.added_keys, vec!["e", "f"]);
    assert_eq!(diff.modified_keys, vec!["b"]);
    assert_eq!(diff.removed_keys, vec!["a"]);
}

#[test]
fn a_signature_change_is_an_update_that_names_the_signature() {
    let previous = object(vec![("signature", Value::text("sig:v1:one"))]);
    let current = object(vec![("signature", Value::text("sig:v1:two"))]);
    let diff = StateTransitionDiff::compute(Some(&previous), Some(&current));
    assert!(diff.is_updated);
    assert!(diff.signature_changed);
    assert_eq!(diff.modified_keys, vec!["signature"]);
    assert!(!diff.spec_changed);
}

#[test]
fn the_two_flags_read_the_top_level_name() {
    let created = object(vec![
        ("spec", Value::Object(text_map(vec![("a", "b")]))),
        ("signature", Value::text("sig:v1:one")),
    ]);
    let diff = StateTransitionDiff::compute(None, Some(&created));
    assert!(diff.is_created);
    assert!(diff.spec_changed);
    assert!(diff.signature_changed);

    let empty = object(vec![("status", Value::Object(text_map(vec![("a", "b")])))]);
    let diff = StateTransitionDiff::compute(Some(&empty), None);
    assert!(diff.is_deleted);
    assert!(!diff.spec_changed);
    assert!(!diff.signature_changed);
}

#[test]
fn nothing_happened_for_an_empty_pair_or_an_unchanged_content() {
    let empty = object(Vec::new());
    let diff = StateTransitionDiff::compute(None, Some(&empty));
    assert_eq!(diff, StateTransitionDiff::none());
    let diff = StateTransitionDiff::compute(Some(&empty), Some(&empty));
    assert_eq!(diff, StateTransitionDiff::none());

    let entry = object(vec![("b", Value::Int(2))]);
    let list = Value::Array(vec![Value::Int(1), Value::Object(entry)]);
    let nested = object(vec![("spec", Value::Object(object(vec![("a", list)])))]);
    let diff = StateTransitionDiff::compute(Some(&nested), Some(&nested));
    assert!(!diff.is_updated);
    assert!(!diff.spec_changed);
}

// `dict.get("spec")` answers `None` both for an absent name and for a name holding `null`, so a
// record that drops a `spec: null` has not changed its spec (models.py L406-407).
#[test]
fn a_null_spec_and_an_absent_spec_are_the_same_answer() {
    let previous = object(vec![("spec", Value::Null), ("x", Value::Int(1))]);
    let current = object(vec![("x", Value::Int(1))]);
    let diff = StateTransitionDiff::compute(Some(&previous), Some(&current));
    assert!(diff.is_updated);
    assert_eq!(diff.removed_keys, vec!["spec"]);
    assert!(!diff.spec_changed);
}
