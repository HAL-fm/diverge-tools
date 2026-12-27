//! Citations: what counts, the order extraction returns, and the order a document lists.

mod support;

use hypothesis_canonize::{CitationKind, document_order, extract_citations, post_to_hypothesis};

/// The texts of a citation list, in order.
fn texts(citations: &[hypothesis_canonize::Citation]) -> Vec<&str> {
    citations
        .iter()
        .map(|citation| citation.text.as_str())
        .collect()
}

/// The kinds of a citation list, in order.
fn kinds(citations: &[hypothesis_canonize::Citation]) -> Vec<CitationKind> {
    citations.iter().map(|citation| citation.kind).collect()
}

// ported: tests/test_research.py::test_extract_citations
#[test]
fn citations_are_grouped_by_kind() {
    let text = "Grounding findings in https://example.org/spec, chat:room/!research:example.org, \
                and urn:diverge:research:actor-lattice-consensus. Duplicate: \
                https://example.org/spec; and urn:proto:spec-v1.";
    let citations = extract_citations(text);
    assert_eq!(
        texts(&citations),
        [
            "https://example.org/spec",
            "chat:room/!research:example.org",
            "urn:diverge:research:actor-lattice-consensus",
            "urn:proto:spec-v1",
        ]
    );
    assert_eq!(
        kinds(&citations),
        [
            CitationKind::WebUrl,
            CitationKind::RoomUri,
            CitationKind::Urn,
            CitationKind::Urn,
        ]
    );
}

#[test]
fn grouping_follows_the_kind_and_not_the_text() {
    // The URN is written first and still comes last: the order is the kind's, and the appearance
    // order only orders one kind against itself.
    let citations = extract_citations(
        "urn:diverge:a:first https://example.org/second chat:room/!third:example.org",
    );
    assert_eq!(
        texts(&citations),
        [
            "https://example.org/second",
            "chat:room/!third:example.org",
            "urn:diverge:a:first",
        ]
    );
}

#[test]
fn a_match_stops_at_a_terminator_and_drops_a_trailing_sentence_mark() {
    let citations = extract_citations(
        "https://example.org/x) https://example.org/y] https://example.org/z> \
         one https://example.org/a,b;c. end urn:p:q;",
    );
    assert_eq!(
        texts(&citations),
        [
            "https://example.org/x",
            "https://example.org/y",
            "https://example.org/z",
            "https://example.org/a,b;c",
            "urn:p:q",
        ]
    );
}

#[test]
fn a_room_uri_is_a_scheme_and_a_room_path() {
    // Any scheme, so a caller with rooms on more than one server keeps both, and no crate carries
    // the name of any server.
    let citations = extract_citations("chat:room/!a:example.org irc:room/%23b:example.net room/x");
    assert_eq!(
        texts(&citations),
        ["chat:room/!a:example.org", "irc:room/%23b:example.net"]
    );
    assert_eq!(
        kinds(&citations),
        [CitationKind::RoomUri, CitationKind::RoomUri]
    );
}

#[test]
fn a_urn_namespace_is_one_to_thirty_two_characters() {
    let long = format!("urn:{}:rest", "a".repeat(32));
    let too_long = format!("urn:{}:rest", "a".repeat(33));
    assert_eq!(extract_citations(&long).len(), 1);
    assert!(extract_citations(&too_long).is_empty());
    // A namespace starts with an alphanumeric, holds no underscore and is followed by a colon.
    assert!(extract_citations("urn:-x:rest").is_empty());
    assert!(extract_citations("urn:a_b:rest").is_empty());
    assert!(extract_citations("urn:a").is_empty());
    assert!(extract_citations("urn:a:").is_empty());
}

#[test]
fn a_scheme_without_a_body_is_not_a_citation() {
    assert!(extract_citations("https://").is_empty());
    assert!(extract_citations("http:// ").is_empty());
    assert!(extract_citations("chat:room/").is_empty());
    assert!(extract_citations("urn:p:").is_empty());
}

#[test]
fn the_document_orders_citations_by_bytes_and_extraction_does_not() {
    // Gotcha 8: the same citations, two questions, two orders. Extraction answers what the text
    // cited and keeps the kind groups; the document answers what it lists and sorts.
    let citations =
        extract_citations("urn:diverge:zeta https://example.org/beta chat:room/!gamma:example.org");
    assert_eq!(
        texts(&citations),
        [
            "https://example.org/beta",
            "chat:room/!gamma:example.org",
            "urn:diverge:zeta",
        ]
    );
    let listed = document_order(citations.iter().map(|citation| citation.text.as_str()));
    assert_eq!(
        listed,
        [
            "chat:room/!gamma:example.org",
            "https://example.org/beta",
            "urn:diverge:zeta",
        ]
    );
    assert_ne!(
        texts(&citations),
        listed,
        "the two orders are different on this fixture"
    );
}

#[test]
fn the_document_order_is_deduplicated_across_a_hypothesis_and_its_comments() {
    let post = hypothesis_canonize::PostView {
        id: "post-1",
        title: Some("One claim"),
        author_handle: "alice",
        content: "See https://example.org/same and https://example.org/other.",
        evidence_url: Some("https://example.org/same"),
        ..hypothesis_canonize::PostView::default()
    };
    let hypothesis = post_to_hypothesis(&post, &support::profile());
    let listed = document_order(
        hypothesis
            .citations
            .iter()
            .map(String::as_str)
            .chain(["https://example.org/same"]),
    );
    assert_eq!(
        listed,
        ["https://example.org/other", "https://example.org/same"]
    );
}

/// A room URI survives punctuation or a digit in front of it.
///
/// The backward walk over the scheme took the bytes that are legal only AFTER a scheme's first
/// character - `-`, `+`, `.` and digits - and then rejected the whole candidate because it did not
/// begin with a letter. So a scheme was dropped whenever the character before it was one of those,
/// which is exactly what a citation in running text often looks like.
#[test]
fn a_room_uri_survives_punctuation_and_digits_in_front_of_it() {
    let cases = [
        "-chat:room/!research:example.org",
        "1chat:room/z",
        ".chat:room/x",
        "+chat:room/x",
        "see -chat:room/!a:example.org",
        "and 2chat:room/p",
    ];
    for text in cases {
        let citations = extract_citations(text);
        let found = texts(&citations);
        assert!(
            found
                .iter()
                .any(|citation| citation.starts_with("chat:room/")),
            "{text:?} should cite a chat:room URI, got {found:?}"
        );
    }
}

/// The scheme must still begin with a letter: with none in front of the marker there is no citation.
#[test]
fn a_room_marker_with_no_scheme_letter_in_front_is_not_a_citation() {
    for text in [":room/x", "-:room/x", "12:room/x", "+.-:room/x"] {
        let citations = extract_citations(text);
        let found = texts(&citations);
        assert!(
            found.is_empty(),
            "{text:?} names no scheme, so it cites nothing: {found:?}"
        );
    }
}
