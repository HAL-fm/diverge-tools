//! The identifier boundary and the stable codes a caller routes on.
//!
//! Both seams take an [`Identifier`], never raw text, so the refusal happens once and where it
//! belongs: in front of the stores, not inside each of them. Everything else here is the vocabulary
//! a deployment logs and alerts on.

use revocation_set::{Identifier, MAX_IDENTIFIER_LEN, Refusal, SourceError};

fn code(text: &str) -> &'static str {
    match Identifier::parse(text) {
        Ok(identifier) => panic!("expected a refusal, got the identifier {identifier}"),
        Err(refusal) => refusal.code(),
    }
}

fn problem(text: &str) -> &'static str {
    match Identifier::parse(text) {
        Ok(identifier) => panic!("expected a refusal, got the identifier {identifier}"),
        Err(Refusal::MalformedIdentifier { problem, .. }) => problem,
        Err(other) => panic!("expected a malformed identifier, got {other}"),
    }
}

#[test]
fn an_empty_identifier_is_refused() {
    assert_eq!(code(""), "malformed_identifier");
    assert_eq!(problem(""), "the identifier is empty");
}

#[test]
fn a_whitespace_identifier_is_refused() {
    assert_eq!(code("   "), "malformed_identifier");
    assert_eq!(code("key 1"), "malformed_identifier");
    assert_eq!(code("\tkey-1"), "malformed_identifier");
}

#[test]
fn a_control_character_is_refused() {
    assert_eq!(code("key\u{7f}1"), "malformed_identifier");
    assert_eq!(code("key\n1"), "malformed_identifier");
}

#[test]
fn a_non_ascii_identifier_is_refused() {
    // Refused rather than normalised: two spellings that look alike are two identifiers, and the
    // crate will not be the component that decides which one a caller meant.
    assert_eq!(code("klju\u{10d}"), "malformed_identifier");
}

#[test]
fn an_identifier_longer_than_the_bound_is_refused() {
    let long = "k".repeat(MAX_IDENTIFIER_LEN + 1);
    assert_eq!(code(&long), "malformed_identifier");
    assert_eq!(problem(&long), "the identifier is longer than 255 bytes");
    // One byte under the bound is an identifier.
    let at_bound = "k".repeat(MAX_IDENTIFIER_LEN);
    assert_eq!(
        Identifier::parse(&at_bound)
            .expect("a 255 byte identifier is accepted")
            .as_str()
            .len(),
        MAX_IDENTIFIER_LEN
    );
}

#[test]
fn an_identifier_that_begins_or_ends_with_a_separator_is_refused() {
    // A trailing slash is how one identifier quietly becomes a prefix of another.
    assert_eq!(code("/key-1"), "malformed_identifier");
    assert_eq!(code("key-1/"), "malformed_identifier");
}

#[test]
fn identifiers_are_kept_exactly_as_they_were_given() {
    // No trimming and no case folding: anything else merges two identifiers into one, and the one
    // it invents may be the one that is not revoked.
    for text in ["Key-1", "key-1", "key:1", "urn:diverge:platform:key:1"] {
        assert_eq!(
            Identifier::parse(text).expect("an identifier").as_str(),
            text
        );
    }
    assert_ne!(
        Identifier::parse("Key-1").expect("an identifier"),
        Identifier::parse("key-1").expect("an identifier")
    );
}

#[test]
fn a_malformed_identifier_refusal_carries_what_arrived() {
    let refusal = Identifier::parse("key 1").expect_err("it is refused");
    match &refusal {
        Refusal::MalformedIdentifier { found, problem } => {
            assert_eq!(found, "key 1");
            assert_eq!(
                *problem,
                "the identifier holds whitespace, a control character or a non-ASCII byte"
            );
        }
        other => panic!("expected a malformed identifier, got {other}"),
    }
    let text = refusal.to_string();
    assert!(
        text.contains("key 1"),
        "the refusal names what arrived: {text}"
    );
    assert!(
        text.contains("whitespace"),
        "the refusal names the problem: {text}"
    );
    assert_eq!(
        refusal.cache_note(),
        None,
        "nothing was asked, so no seam has a note to give"
    );
}

#[test]
fn every_refusal_has_a_stable_code() {
    assert_eq!(
        Identifier::parse("").expect_err("it is refused").code(),
        "malformed_identifier"
    );
    let failed = Refusal::SourceFailed {
        cache: revocation_set::CacheNote::Unsupported,
        problem: SourceError::new("unreachable"),
    };
    assert_eq!(failed.code(), "source_failed");
    assert!(failed.to_string().contains("unreachable"));
}

#[test]
fn the_identifier_bound_is_stated_once() {
    assert_eq!(MAX_IDENTIFIER_LEN, 255);
}
