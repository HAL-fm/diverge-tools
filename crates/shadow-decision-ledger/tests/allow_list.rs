//! What a line can and cannot carry, and why the second is not a filter.
//!
//! The claim under test is negative - no raw log or payload content can appear in a line - and a
//! negative claim is worth nothing if it is only a promise about today's code. So it is tested three
//! ways:
//!
//! - a caller holding raw content builds the fullest line it can, and the content is not in it;
//! - the same sentence put in the one prose slot *is* written out, which shows that nothing is being
//!   stripped: the difference is the slot, and there is no slot for a log;
//! - the line's shape does not follow its content. A decision with every field filled and a decision
//!   with none produce the same field set, in the same order, because the shape is an array with one
//!   slot per declared field and there is nowhere else for a key to come from.

mod support;

use shadow_decision_ledger::{
    Answer, Decision, Envelope, Field, LedgerLine, Text, Token, Value, Verdict,
};
use support::*;

/// Text a tenant's log line would carry, in the shape a log line carries it.
const LOG_TEXT: [&str; 6] = [
    "remaining connection slots",
    "fatal error",
    "secret_pw123",
    "NullPointerException",
    "gateway timeout",
    "out of memory",
];

/// What a caller has in hand when an event arrives.
///
/// This is the caller the property is about: it holds the message, the sanitized preview and the
/// structured metadata, and it is the caller that decides what to do with them. Nothing in this crate
/// accepts the first two.
struct CallerWithRawContent {
    raw_message: String,
    sanitized_preview: String,
    container: String,
}

impl CallerWithRawContent {
    fn new() -> Self {
        Self {
            raw_message: "fatal error: remaining connection slots exhausted: secret_pw123"
                .to_owned(),
            sanitized_preview: "fatal error: remaining connection slots exhausted: ***".to_owned(),
            container: "api-7".to_owned(),
        }
    }
}

/// The field names of a line, in the order it carries them.
fn keys(line: &LedgerLine) -> Vec<&'static str> {
    line.fields().map(|(field, _)| field.name()).collect()
}

#[test]
fn a_caller_holding_raw_content_cannot_get_it_into_a_line() {
    let caller = CallerWithRawContent::new();

    // The only thing from the event a line can be told about is its structured metadata, and the
    // caller has to hand that over itself. There is no argument here for the message: `build` takes a
    // decision, a rule outcome and an envelope, and none of the three has a place to keep one.
    let envelope = Envelope::new(stamp(NOW), token("tenant-a"))
        .with_container(Token::parse(&caller.container).expect("a container"));
    let decision = Decision {
        verdict: Verdict::act("restart").expect("an action label"),
        reason_code: Some(token("severity_gate")),
        failed_checks: vec![token("restart_discards_state")],
        ..Decision::default()
    };
    let line = LedgerLine::build(&decision, &rule_acted(), &envelope).expect("a line");
    let rendered = line.to_string();

    for text in LOG_TEXT {
        assert!(
            !rendered.contains(text),
            "{text:?} reached the line, and no field was ever meant to hold it"
        );
    }
    assert!(!rendered.contains(&caller.raw_message));
    assert!(!rendered.contains(&caller.sanitized_preview));

    // The names a payload would arrive under are not field names, so they are not slots either.
    for name in [
        "raw_message",
        "sanitized_preview",
        "payload",
        "body",
        "message",
        "preview",
        "log",
    ] {
        assert!(
            Field::parse(name).is_none(),
            "{name} is not a declared field, so a line has no slot for it"
        );
    }

    // And it is not filtered on the way out: the same sentence, in the one slot that holds prose,
    // is written into the line verbatim. The difference between the two cases is the slot.
    let prose_decision = Decision {
        reason_summary: Some(prose(LOG_TEXT[1])),
        ..Decision::default()
    };
    let prose_line = LedgerLine::build(&prose_decision, &rule_idle(), &envelope).expect("a line");
    assert!(
        prose_line.to_string().contains(LOG_TEXT[1]),
        "the prose slot writes what it is given, which is why it is the only prose slot"
    );

    // What stops the rest is the shape of a value, not a filter applied to it: a log line is not one
    // token, an excerpt is bounded, and a multi-line excerpt is refused rather than joined.
    let not_a_token = Token::parse(&caller.raw_message).expect_err("a log line is not a token");
    assert_eq!(not_a_token.code(), "malformed_value");
    assert!(not_a_token.to_string().contains("token"));
    let too_long = Text::parse(&caller.raw_message.repeat(20)).expect_err("over the bound");
    assert_eq!(too_long.code(), "malformed_value");
    let multi_line = Text::parse("first line\nsecond line").expect_err("two lines");
    assert_eq!(multi_line.code(), "malformed_value");
    assert!(
        multi_line.to_string().contains("control character"),
        "a line is one line: {multi_line}"
    );
}

#[test]
fn the_line_has_no_slot_for_a_field_the_allow_list_does_not_declare() {
    // The emptiest decision a caller can write, and the fullest one. Two lines, one shape.
    let empty =
        LedgerLine::build(&Decision::default(), &rule_idle(), &bare_envelope()).expect("a line");
    let full = LedgerLine::build(&full_decision(), &rule_mixed(), &envelope()).expect("a line");

    assert_eq!(
        keys(&empty),
        keys(&full),
        "the shape of a line does not follow what the decision happens to carry"
    );
    assert_eq!(
        keys(&full),
        Field::ALL
            .iter()
            .map(|field| field.name())
            .collect::<Vec<_>>(),
        "a line carries the declared fields, in the declared order"
    );

    // One slot per field, each named once: the array is exactly as long as the declaration, so there
    // is no free slot for a thirty-second name.
    assert_eq!(keys(&full).len(), Field::COUNT);
    let mut distinct = keys(&full);
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), Field::COUNT, "no field is named twice");

    // A field outside the declaration cannot be reached from a value either: a caller can build any
    // `Value` it likes, and there is no function that puts one into a line under a name of the
    // caller's choosing.
    let smuggled = Value::text("fatal error: secret_pw123");
    let mut every_value = Vec::new();
    for (field, slot) in full.fields() {
        if let Some(written) = slot {
            every_value.push((field.name(), written.clone()));
        }
    }
    assert!(
        every_value.iter().all(|(_, written)| *written != smuggled),
        "a value built by hand is not in the line unless a slot was built from the decision"
    );
    assert_eq!(
        every_value.len(),
        Field::COUNT - 1,
        "a fully filled decision fills every slot it can, and invents none: the one empty slot is \
         the disagreement word, because this line agrees"
    );
    assert_eq!(full.field(Field::DisagreementType), None);

    // The names a line could carry are the names of the fields, which is a closed list a reader can
    // audit: adding one is a change to `Field`, in public.
    for (field, _) in full.fields() {
        assert_eq!(Field::parse(field.name()), Some(field));
    }
}

#[test]
fn the_fields_the_line_writes_are_the_fields_it_declares() {
    // Parsing the rendered line back is the reader's view: the keys and their order are the
    // declaration, and no key exists that `Field::parse` does not know.
    let line = LedgerLine::build(&full_decision(), &rule_acted(), &envelope()).expect("a line");
    let rendered = line.to_string();
    let parsed: serde_json::Value = serde_json::from_str(&rendered).expect("one valid JSON object");
    let object = parsed.as_object().expect("an object");
    assert_eq!(object.len(), Field::COUNT);
    // A JSON reader hands the keys back in its own order, so what is compared here is the set: it is
    // the declaration, with no key added and none missing. The order in the bytes is asserted in
    // `determinism.rs`, against the string the port writes.
    let mut written: Vec<&str> = object.keys().map(String::as_str).collect();
    written.sort_unstable();
    let mut declared: Vec<&str> = Field::ALL.iter().map(|field| field.name()).collect();
    declared.sort_unstable();
    assert_eq!(written, declared, "the keys are the declaration");
    for key in written {
        assert!(Field::parse(key).is_some(), "{key} is not a declared field");
    }
}

#[test]
fn an_answer_and_a_threshold_named_twice_are_refused() {
    // Two answers for one question and two thresholds for one name are a contradiction, not a
    // duplicate to be collapsed: the line would not say which applies.
    let two_answers = Decision {
        answers: vec![
            Answer::new(token("severity"), token("critical")),
            Answer::new(token("severity"), token("warning")),
        ],
        ..Decision::default()
    };
    let refusal = LedgerLine::build(&two_answers, &rule_idle(), &bare_envelope())
        .expect_err("one question, two answers");
    assert_eq!(refusal.code(), "duplicate_entry");
    assert!(refusal.to_string().contains("severity"), "{refusal}");

    let two_thresholds = Decision {
        thresholds_applied: vec![threshold("severity", 0.8), threshold("severity", 0.9)],
        ..Decision::default()
    };
    let refusal = LedgerLine::build(&two_thresholds, &rule_idle(), &bare_envelope())
        .expect_err("one threshold, two values");
    assert_eq!(refusal.code(), "duplicate_entry");
}

#[test]
fn a_value_that_is_not_the_shape_of_its_slot_is_refused() {
    // Each refusal names the slot it was reading, so an operator fixes the producer rather than the
    // ledger. None of these values has a slot it could be written into approximately.
    let cases: [(Result<(), shadow_decision_ledger::Refusal>, &str); 6] = [
        (Token::parse("").map(drop), "token"),
        (Token::parse("two words").map(drop), "token"),
        (
            Token::parse(&"a".repeat(shadow_decision_ledger::MAX_TOKEN_LEN + 1)).map(drop),
            "token",
        ),
        (Text::parse("tab\there").map(drop), "text"),
        (
            shadow_decision_ledger::Prefix::parse("a b").map(drop),
            "prefix",
        ),
        (
            shadow_decision_ledger::Confidence::new(1.4).map(drop),
            "confidence",
        ),
    ];
    for (result, slot) in cases {
        let refusal = result.expect_err("refused");
        assert_eq!(refusal.code(), "malformed_value");
        assert!(
            refusal.to_string().contains(slot),
            "the refusal names the {slot}: {refusal}"
        );
    }

    // A timestamp is one spelling, and a real beyond the range a confidence is meaningful in is
    // refused rather than clamped.
    let stamp = shadow_decision_ledger::Timestamp::parse("2026-12-26 00:00:00Z")
        .expect_err("not the one spelling");
    assert_eq!(stamp.code(), "malformed_value");
    assert!(stamp.to_string().contains("timestamp"));
    assert!(shadow_decision_ledger::Confidence::new(f64::NAN).is_err());
    assert!(shadow_decision_ledger::Confidence::new(-0.1).is_err());
    assert!(shadow_decision_ledger::Confidence::new(0.0).is_ok());
    assert!(shadow_decision_ledger::Confidence::new(1.0).is_ok());
}
