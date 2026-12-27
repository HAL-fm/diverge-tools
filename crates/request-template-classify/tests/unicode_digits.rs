//! The hand-written decimal-digit predicate, proved against the pattern the reference used.
//!
//! `\d` means the Unicode `Nd` category in the reference's regular expressions, so the matcher here
//! must mean the same thing. This file compares the predicate against `\p{Nd}` for **every** scalar
//! value rather than on a sample, then pins the two cases that a `[0-9]` matcher gets wrong and the
//! two that a `char::is_numeric` matcher would get wrong.

use std::collections::BTreeSet;

use regex::Regex;
use request_template_classify::normalise;
use request_template_classify::unicode::is_decimal_digit;

#[test]
fn the_predicate_is_the_unicode_nd_category_for_every_code_point() {
    let every: String = char::from_u32(0)
        .into_iter()
        .chain((1..=0x10FFFFu32).filter_map(char::from_u32))
        .collect();
    let pattern = Regex::new(r"\p{Nd}").expect("a valid pattern");

    let mut expected = BTreeSet::new();
    for found in pattern.find_iter(&every) {
        if let Some(character) = every[found.start()..].chars().next() {
            expected.insert(character);
        }
    }

    let mut actual = BTreeSet::new();
    for character in every.chars() {
        if is_decimal_digit(character) {
            actual.insert(character);
        }
    }

    assert_eq!(actual.len(), expected.len(), "the same number of digits");
    assert_eq!(actual, expected, "the same digits");
}

#[test]
fn arabic_indic_and_fullwidth_digits_are_digits() {
    // A `[0-9]` matcher would leave both of these in the template, and so produce a different
    // lookup key for the same request.
    assert_eq!(normalise("/\u{661}\u{662}"), "/{n}");
    assert_eq!(normalise("/\u{ff11}\u{ff12}"), "/{n}");
    assert!(is_decimal_digit('\u{661}'));
    assert!(is_decimal_digit('\u{ff11}'));
}

#[test]
fn characters_that_are_numeric_but_not_decimal_digits_are_left_alone() {
    // A superscript two is in `No`, and a Roman numeral eight is in `Nl`. Neither is `Nd`, so
    // neither is a digit: `char::is_numeric` would have replaced both.
    assert!(!is_decimal_digit('\u{b2}'));
    assert!(!is_decimal_digit('\u{2167}'));
    assert_eq!(normalise("/x\u{b2}"), "/x\u{b2}");
    assert_eq!(normalise("/x\u{2167}"), "/x\u{2167}");
}

#[test]
fn ascii_digits_are_digits() {
    assert!(is_decimal_digit('0'));
    assert!(is_decimal_digit('9'));
    assert!(!is_decimal_digit('/'));
}
