//! Control characters in a receipt field render as valid JSON.
//!
//! The renderer writes the rest of C0 as `\u00xx`, and it used to emit only the low nibble: three
//! hex digits instead of four, and for U+0010..=U+001F the high digit was dropped altogether. Both
//! halves of that range produced a receipt no JSON parser would read, so a caller whose reason or
//! step name carried a control character lost the record it had just been handed.
//!
//! The two halves fail differently, so both are covered: below U+0010 a single digit is still a
//! digit and the escape is merely short, while from U+0010 the digit that goes missing is a real
//! one and the rendered value is wrong as well as unparseable.

mod support;

use reversal_plan::{IsolationRequest, Operation, StepOutcome, StoreOutcome};

/// The C0 code points that take the `\u00xx` branch: everything below U+0020 except the five that
/// have a short escape (`\n`, `\r`, `\t`, `\b`, `\f`).
fn escaped_as_four_digits() -> Vec<char> {
    (0u32..0x20)
        .filter_map(char::from_u32)
        .filter(|character| !matches!(character, '\n' | '\r' | '\t' | '\u{8}' | '\u{c}'))
        .collect()
}

/// An isolation receipt whose reason is the text supplied.
fn receipt_with_reason(reason: &str) -> String {
    let request = IsolationRequest::new(
        support::TENANT,
        reason,
        "tars",
        support::paths_all_ok(),
        support::instant(1_700_000_000.0),
    )
    .expect("a reason was supplied");
    let applied = request
        .apply(
            Operation::Isolate,
            &support::done(4),
            &StoreOutcome::Written,
        )
        .expect("four paths, four outcomes");
    applied.receipt().render()
}

/// Every control character the four-digit branch covers is escaped with four digits, and the
/// rendered receipt parses back to the reason it was built from.
///
/// One code point per test run would be 27 test binaries' worth of noise; the loop asserts the same
/// property for each, and names the offending code point when it fails.
#[test]
fn every_escaped_control_character_keeps_four_digits_and_survives_a_parser() {
    for character in escaped_as_four_digits() {
        let code = u32::from(character);
        let reason = format!("before{character}after");
        let rendered = receipt_with_reason(&reason);

        let escape = format!("\\u{code:04x}");
        assert!(
            rendered.contains(&escape),
            "U+{code:04X} must render as {escape}, got {rendered}"
        );

        let parsed: serde_json::Value = serde_json::from_str(&rendered).unwrap_or_else(|error| {
            panic!("U+{code:04X} produced invalid JSON ({error}): {rendered}")
        });
        assert_eq!(
            parsed.get("reason").and_then(serde_json::Value::as_str),
            Some(reason.as_str()),
            "U+{code:04X} must round-trip through the parser"
        );
    }
}

/// The two halves of the range, at the code points the report named, in one receipt together.
///
/// U+001F is where the high digit used to vanish, U+0010 is the first code point with a non-zero
/// high nibble, and U+0001 is the short-escape case that stayed three digits long.
#[test]
fn the_reported_code_points_render_as_four_hex_digits() {
    let rendered = receipt_with_reason("incident\u{1}forty-two\u{10}and\u{1f}closed");
    assert!(rendered.contains("\\u0001"), "U+0001: {rendered}");
    assert!(rendered.contains("\\u0010"), "U+0010: {rendered}");
    assert!(rendered.contains("\\u001f"), "U+001F: {rendered}");
    assert!(
        !rendered.contains("\\u00f\"")
            && !rendered.contains("\\u000\"")
            && !rendered.contains("\\u001\""),
        "no escape may end at three digits: {rendered}"
    );
    let parsed: serde_json::Value = serde_json::from_str(&rendered).expect("valid JSON");
    assert_eq!(
        parsed.get("reason").and_then(serde_json::Value::as_str),
        Some("incident\u{1}forty-two\u{10}and\u{1f}closed")
    );
}

/// A receipt line carries no raw control character: every one is escaped, so the record is one
/// readable line whatever the caller's text contains.
#[test]
fn a_rendered_receipt_carries_no_raw_control_character() {
    let reason = escaped_as_four_digits().into_iter().collect::<String>();
    let rendered = receipt_with_reason(&reason);
    for character in rendered.chars() {
        let code = u32::from(character);
        assert!(
            code >= 0x20,
            "a raw U+{code:04X} reached the receipt line: {rendered}"
        );
    }
    let parsed: serde_json::Value = serde_json::from_str(&rendered).expect("valid JSON");
    assert_eq!(
        parsed.get("reason").and_then(serde_json::Value::as_str),
        Some(reason.as_str())
    );
}

/// The other text fields take the same path: an actor and a failed step's reason are escaped too,
/// because the defect was in the string writer every field goes through.
#[test]
fn an_actor_and_a_step_reason_are_escaped_as_well() {
    let request = IsolationRequest::new(
        support::TENANT,
        "incident 42",
        "tars\u{1f}on-call",
        support::paths_all_ok(),
        support::instant(1_700_000_000.0),
    )
    .expect("a reason was supplied");
    let outcomes = vec![
        StepOutcome::failed("timed out\u{10}after 30s"),
        StepOutcome::Done,
        StepOutcome::Done,
        StepOutcome::Done,
    ];
    let applied = request
        .apply(Operation::Isolate, &outcomes, &StoreOutcome::Written)
        .expect("four paths, four outcomes");
    let rendered = applied.receipt().render();

    assert!(rendered.contains("\\u001f"), "the actor: {rendered}");
    assert!(rendered.contains("\\u0010"), "the step reason: {rendered}");
    let parsed: serde_json::Value = serde_json::from_str(&rendered).expect("valid JSON");
    assert_eq!(
        parsed.get("actor").and_then(serde_json::Value::as_str),
        Some("tars\u{1f}on-call")
    );
    let detail = parsed.get("detail").expect("a detail block");
    let detail_text = detail.to_string();
    assert!(
        detail_text.contains("timed out\\u0010after 30s"),
        "the failed step's reason: {detail_text}"
    );
}
