//! The eight ingest tests, ported, and nothing else.
//!
//! The reference's extractor read a file and built a node. Reading the file and shaping the node
//! stay with the caller here, so each ported test exercises the extraction itself: the paragraph,
//! the cleaning, the badge and list filters. Every test names the source test it came from.

use hyperdex_search::opening_paragraph;

// ported: tests/test_ingest.py::test_takes_the_first_prose_paragraph (ingest L84)
#[test]
fn takes_the_first_prose_paragraph() {
    let body = "# Title\n\nWhat the system is, in one clear sentence.\n\nSecond paragraph.";
    assert_eq!(
        opening_paragraph(body),
        "What the system is, in one clear sentence."
    );
}

// ported: tests/test_ingest.py::test_skips_a_leading_table
#[test]
fn skips_a_leading_table() {
    let body =
        "# T\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nThe real sentence that explains it clearly.";
    assert!(opening_paragraph(body).starts_with("The real sentence"));
}

// ported: tests/test_ingest.py::test_skips_html_comments
#[test]
fn skips_html_comments() {
    let body = "<!-- imported from somewhere -->\n\nA real paragraph of sufficient length.";
    assert_eq!(
        opening_paragraph(body),
        "A real paragraph of sufficient length."
    );
}

// ported: tests/test_ingest.py::test_skips_a_list_only_block
#[test]
fn skips_a_list_only_block() {
    let body = "- Source: x\n- Epic: y\n- Labels: a;b\n\nThe prose that follows the field dump.";
    assert_eq!(
        opening_paragraph(body),
        "The prose that follows the field dump."
    );
}

// ported: tests/test_ingest.py::test_skips_blockquotes
#[test]
fn skips_blockquotes() {
    let body = "> ingested by tool\n\nA genuine paragraph about the thing itself.";
    assert_eq!(
        opening_paragraph(body),
        "A genuine paragraph about the thing itself."
    );
}

// ported: tests/test_ingest.py::test_strips_markdown_emphasis_and_links
#[test]
fn strips_markdown_emphasis_and_links() {
    let body = "A paragraph with **bold** and a [link](http://x) inside it.";
    assert_eq!(
        opening_paragraph(body),
        "A paragraph with bold and a link inside it."
    );
}

// ported: tests/test_ingest.py::test_skips_a_badge_wall
#[test]
fn skips_a_badge_wall() {
    let body = "# Project\n\n[![Go](https://img/x.svg)](https://go.dev)\n[![CI](https://img/y.svg)](https://ci.example)\n\nThe project is a control plane for streaming things.\n";
    assert!(opening_paragraph(body).starts_with("The project is a control plane"));
}

// ported: tests/test_ingest.py::test_a_badge_only_document_has_no_answer
#[test]
fn a_badge_only_document_has_no_answer() {
    let body = "# Project\n\n[![Go](https://img/x.svg)](https://go.dev)\n";
    assert!(opening_paragraph(body).chars().count() < 25);
}
