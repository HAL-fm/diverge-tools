//! The port against the reference's own answers, recorded in `tests/vectors/reference.json`.
//!
//! The file was produced by running the reference: `shim.py` imported by path with a temporary
//! watched directory, its clock, process id and host replaced for the name cases, and `deliver`
//! called for the delivery case. Each case asserts the recorded answer, and the cases the crate
//! refuses assert the refusal *and* that the recorded answer really is the one being refused, so a
//! divergence cannot sit in the file unnoticed.

mod support;

use ingress_spool::{Instant, NameParts, Payload};
use serde_json::Value;
use support::{cases, raw, reference};

/// Cases where the reference produced text the crate refuses, and the refusal each one earns.
const REFUSED: [(&str, &str); 5] = [
    ("header not a pair", "header_not_pair"),
    ("header is a string", "header_not_text"),
    ("contents not text", "contents_not_text"),
    ("injection as written", "header_value_control"),
    ("colon in name as written", "header_name_char"),
];

fn refused_code(case: &str) -> Option<&'static str> {
    let mut found = None;
    for (name, code) in REFUSED {
        if name == case {
            found = Some(code);
        }
    }
    found
}

/// The reference's serialisation, case by case, from the file it produced.
#[test]
fn serialisation_matches_the_reference() {
    let vectors = reference();
    assert_eq!(vectors["source"].as_str(), Some("shim.py"));
    let recorded = cases(&vectors, "serialize");
    assert!(recorded.len() >= 20, "the recorded case set shrank");

    for case in recorded {
        let name = case["name"].as_str().expect("a recorded case name");
        // The reference reads the body's `message` field; the crate takes what the caller found
        // for it, so the round trip starts at the body.
        let body = raw(&case["payload"]);
        let message = body.field("message");
        match refused_code(name) {
            Some(code) => {
                let refusal = match Payload::from_message(message) {
                    Ok(_) => panic!("case {name} was accepted, and this crate refuses it"),
                    Err(refusal) => refusal,
                };
                assert_eq!(refusal.code(), code, "case {name}");
                // The divergence is real: the reference either answered with text or raised, and
                // both are recorded in the file.
                match case.get("text") {
                    Some(Value::String(text)) => assert!(!text.is_empty(), "case {name}"),
                    _ => {
                        let raised = case["raises"].as_str().expect("the reference raised");
                        assert!(
                            raised.starts_with("ValueError") || raised.starts_with("TypeError"),
                            "case {name} raised {raised}"
                        );
                    }
                }
            }
            None => {
                let payload = match Payload::from_message(message) {
                    Ok(payload) => payload,
                    Err(refusal) => panic!("case {name} was refused: {refusal}"),
                };
                let expected = match case.get("text") {
                    Some(Value::String(text)) => text,
                    _ => panic!("case {name} recorded no text"),
                };
                assert_eq!(&payload.render(), expected, "case {name}");
            }
        }
    }
}

/// The reference's file names, from the file it produced.
///
/// `shim.py::maildir_new_filename`, lines 33-37: `<seconds>.M<pid>P<microseconds>.<host>`, with the
/// microseconds taken from the epoch count modulo one million and no part padded.
#[test]
fn names_match_the_reference() {
    let vectors = reference();
    let recorded = cases(&vectors, "names");
    assert!(recorded.len() >= 3, "the recorded name set shrank");

    for case in recorded {
        let seconds = case["seconds"].as_i64().expect("recorded seconds");
        let micros = u32::try_from(case["micros"].as_u64().expect("recorded micros"))
            .expect("recorded micros fit");
        let pid = u32::try_from(case["pid"].as_u64().expect("recorded pid")).expect("pid fits");
        let host = case["host"].as_str().expect("recorded host");
        let expected = case["text"].as_str().expect("recorded name");
        let parts = NameParts::new(
            Instant::at(seconds, micros).expect("a recorded instant"),
            pid,
            host,
            None,
        )
        .expect("a recorded name");
        assert_eq!(parts.render(), expected, "name case {host}");
    }
}

/// The bytes a delivery left in the destination directory, from the file the reference produced.
///
/// The reference writes the staging file and renames it (`shim.py`, lines 62-64); the file records
/// one name in the destination and none left in staging. The crate performs no write, so what is
/// asserted here is the bytes it hands the caller, which are what the reference wrote.
///
/// ported: shim.py::deliver, lines 56-64 (measured delivery).
#[test]
fn delivered_bytes_match_the_reference() {
    let vectors = reference();
    let recorded = cases(&vectors, "deliver");
    assert!(!recorded.is_empty(), "the recorded delivery set is empty");

    for case in recorded {
        let name = case["name"].as_str().expect("a recorded case name");
        let body = raw(&case["payload"]);
        let payload = Payload::from_message(body.field("message")).expect("a valid body");
        let expected = case["text"].as_str().expect("recorded text");
        assert_eq!(&payload.render(), expected, "case {name}");
        assert_eq!(payload.bytes(), expected.as_bytes().to_vec(), "case {name}");
        // Recorded, not asserted against the crate: the reference left exactly one delivered file
        // and an empty staging directory, which is what a caller of this crate produces by
        // writing the staging name and renaming to the destination name.
        assert_eq!(
            case["files_in_destination"].as_u64(),
            Some(1),
            "case {name}"
        );
        assert_eq!(case["files_in_staging"].as_u64(), Some(0), "case {name}");
    }
}

/// The two gotcha cases in the file are the reference writing a header the crate refuses: the
/// recorded text carries the injected line, which is why the refusal exists.
#[test]
fn the_recorded_injections_are_what_the_crate_refuses() {
    let vectors = reference();
    for case in cases(&vectors, "serialize") {
        let name = case["name"].as_str().expect("a recorded case name");
        if name == "injection as written" {
            let text = case["text"].as_str().expect("recorded text");
            assert!(
                text.contains("\r\nBcc: x@y"),
                "the injection is in the recorded text"
            );
        }
        if name == "colon in name as written" {
            let text = case["text"].as_str().expect("recorded text");
            assert!(
                text.starts_with("Bad:Name: v"),
                "the colon is in the recorded name"
            );
        }
    }
}
