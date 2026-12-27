//! The two keys, and the answer to "is this the same thing".
//!
//! Ported from the reference's `tests/test_fungibility.py`, plus the pinned vectors and the
//! delimiter refusal the story asks for. Each ported test says which case it comes from by what
//! that case covers:
//!
//! | covers | this test |
//! |---|---|
//! | one item at one revision is interchangeable with itself | [`same_revision_is_the_same_thing`] |
//! | a new revision is a different thing | [`new_revision_is_a_different_thing`] |
//! | two items at the same revision are different things | [`different_items_differ`] |
//! | the item key is the same on every call and 64 characters long | [`key_is_stable`] |
//! | the draw key moves with the seed hash and with the version | [`draw_key_changes_with_seed_and_version`] |

use revision_identity::{draw_key, interchangeable, item_key};

/// 64 lowercase hex characters, and nothing else.
fn is_lower_hex(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

// ported: tests/test_fungibility.py (one item at one revision is interchangeable with itself)
#[test]
fn same_revision_is_the_same_thing() {
    assert!(interchangeable((7, 1), (7, 1)));
}

// ported: tests/test_fungibility.py (a new revision is a different thing)
#[test]
fn new_revision_is_a_different_thing() {
    assert!(!interchangeable((7, 1), (7, 2)));
}

// ported: tests/test_fungibility.py (two items at the same revision are different things)
#[test]
fn different_items_differ() {
    assert!(!interchangeable((7, 1), (8, 1)));
}

// ported: tests/test_fungibility.py (the item key is stable and 64 characters long)
#[test]
fn key_is_stable() {
    assert_eq!(item_key(7, 1), item_key(7, 1));
    assert_eq!(item_key(7, 1).len(), 64);
}

// ported: tests/test_fungibility.py (the draw key moves with the seed hash and the version)
#[test]
fn draw_key_changes_with_seed_and_version() {
    let key = draw_key("films-2026-11", "abc", 1).expect("a collection with no delimiter");
    assert_ne!(
        key,
        draw_key("films-2026-11", "abd", 1).expect("a collection with no delimiter")
    );
    assert_ne!(
        key,
        draw_key("films-2026-11", "abc", 2).expect("a collection with no delimiter")
    );
}

// --------------------------------------------------------------------------- #
// The pinned vectors
// --------------------------------------------------------------------------- #

/// Pinned by the story and reproduced by the reference: the domain tag, the item id, the revision.
#[test]
fn the_item_key_vector_is_pinned() {
    assert_eq!(
        item_key(7, 1),
        "eb7e280426b953e897ca99fe87b1dc7fe768bd467e67f9f91e9a5caa669b030c"
    );
}

/// Pinned by the story and reproduced by the reference: the draw tag, the collection, the seed
/// hash, the version.
#[test]
fn the_draw_key_vector_is_pinned() {
    assert_eq!(
        draw_key("films-2026-11", "abc", 1).expect("a collection with no delimiter"),
        "ff4ee76116eab34168af5221aef237bf7eee24b6d248e6220ac41bc1d069012e"
    );
}

#[test]
fn both_keys_are_lowercase_hex() {
    assert!(is_lower_hex(&item_key(7, 1)));
    assert!(is_lower_hex(&item_key(-7, 0)));
    assert!(is_lower_hex(
        &draw_key("films-2026-11", "abc", 1).expect("a collection with no delimiter")
    ));
}

#[test]
fn interchangeable_follows_the_keys() {
    // Interchangeable exactly when the keys are equal, so the predicate never disagrees with the
    // key it is defined by.
    for (a, b) in [
        ((7, 1), (7, 1)),
        ((7, 1), (7, 2)),
        ((7, 1), (8, 1)),
        ((0, 0), (0, 0)),
    ] {
        assert_eq!(
            interchangeable(a, b),
            item_key(a.0, a.1) == item_key(b.0, b.1),
            "{a:?} against {b:?}"
        );
    }
}

// --------------------------------------------------------------------------- #
// Gotcha 2: a delimiter in a joined field
// --------------------------------------------------------------------------- #

#[test]
fn a_delimiter_in_a_collection_is_refused() {
    let error = draw_key("a:b", "c", 1).expect_err("a collection slug may not contain a colon");
    assert_eq!(error.code(), "collection_delimiter");

    // The two inputs the reference could not tell apart. Both are refused here, so neither can
    // share an identity with the other.
    let other = draw_key("a", "b:c", 1).expect_err("a seed hash may not contain a colon");
    assert_eq!(other.code(), "seed_hash_delimiter");
}

#[test]
fn a_collection_without_a_delimiter_is_accepted() {
    // A slug is free text: only the delimiter the encoding joins with is refused.
    for collection in ["films-2026-11", "a-b_c.d", "a b", ""] {
        let key = draw_key(collection, "abc", 1).expect("no delimiter in the collection");
        assert!(is_lower_hex(&key), "collection {collection:?}");
    }
}
