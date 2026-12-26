//! Extraction: what a block is, and every way a malformed one is refused.

mod support;

use knowledge_gate::Error;
use knowledge_gate::frontmatter::{Item, RawValue, extract};

/// The refusal for a document, or a panic naming what was accepted instead.
fn refusal(text: &str) -> Error {
    match extract(text) {
        Ok(frontmatter) => panic!("expected a refusal, found {frontmatter:?}"),
        Err(error) => error,
    }
}

#[test]
fn extracts_the_block_and_the_body() {
    let frontmatter = extract(support::DOCUMENT).expect("a well-formed block");
    let keys: Vec<&str> = frontmatter
        .entries
        .iter()
        .map(|entry| entry.key.as_str())
        .collect();
    assert_eq!(keys, ["title", "owner", "tags", "cites", "revision"]);
    assert_eq!(
        frontmatter.entries[0].value,
        RawValue::Scalar("Retention policy".to_owned())
    );
    assert_eq!(
        frontmatter.entries[2].value,
        RawValue::List(vec![
            Item {
                value: "policy".to_owned(),
                line: 5,
            },
            Item {
                value: "retention".to_owned(),
                line: 6,
            },
        ])
    );
    assert_eq!(frontmatter.entries[4].line, 9);
    assert_eq!(frontmatter.body_line, 11);
    assert!(frontmatter.body.starts_with("\n# Retention policy"));
    assert_eq!(
        frontmatter.entry("revision").map(|entry| entry.line),
        Some(9)
    );
}

#[test]
fn accepts_the_end_marker_as_a_closing_line() {
    let frontmatter = extract("---\ntitle: A\n...\nbody\n").expect("a block closed by `...`");
    assert_eq!(frontmatter.entries.len(), 1);
    assert_eq!(frontmatter.body, "body\n");
}

#[test]
fn accepts_a_carriage_return_line_ending() {
    let frontmatter =
        extract("---\r\ntitle: A\r\n---\r\nbody\r\n").expect("a block with CRLF lines");
    assert_eq!(
        frontmatter.entries[0].value,
        RawValue::Scalar("A".to_owned())
    );
}

#[test]
fn accepts_quoted_scalars_and_their_escapes() {
    let frontmatter =
        extract("---\ntitle: \"a \\\"quoted\\\" \\\\ value\"\nnode: 'it''s literal'\n---\n")
            .expect("quoted scalars");
    assert_eq!(
        frontmatter.entries[0].value,
        RawValue::Scalar("a \"quoted\" \\ value".to_owned())
    );
    assert_eq!(
        frontmatter.entries[1].value,
        RawValue::Scalar("it's literal".to_owned())
    );
}

#[test]
fn a_hash_inside_a_value_is_part_of_the_value() {
    let frontmatter = extract("---\ntitle: chapter #2\n---\n").expect("a plain scalar");
    assert_eq!(
        frontmatter.entries[0].value,
        RawValue::Scalar("chapter #2".to_owned())
    );
}

#[test]
fn accepts_comments_and_blank_lines_between_entries() {
    let frontmatter = extract("---\n# a note\n\ntitle: A\n\n---\n").expect("a block with comments");
    assert_eq!(frontmatter.entries.len(), 1);
}

#[test]
fn a_key_with_no_value_is_absent_rather_than_empty() {
    let frontmatter = extract("---\ntitle:\n---\n").expect("a null value");
    assert_eq!(frontmatter.entries[0].value, RawValue::Absent);
}

#[test]
fn an_empty_quoted_scalar_is_not_the_same_as_absent() {
    let frontmatter = extract("---\ntitle: \"\"\n---\n").expect("an empty quoted scalar");
    assert_eq!(
        frontmatter.entries[0].value,
        RawValue::Scalar(String::new())
    );
}

#[test]
fn refuses_a_document_that_does_not_open_with_a_block() {
    assert_eq!(refusal("# A title\n"), Error::MissingFrontmatter);
    assert_eq!(refusal(""), Error::MissingFrontmatter);
    assert_eq!(refusal("\n---\ntitle: A\n---\n"), Error::MissingFrontmatter);
    assert_eq!(refusal(" ---\ntitle: A\n---\n"), Error::MissingFrontmatter);
}

#[test]
fn refuses_a_block_that_is_never_closed() {
    assert_eq!(
        refusal("---\ntitle: A\n"),
        Error::UnterminatedFrontmatter { opened: 1 }
    );
}

#[test]
fn refuses_a_line_with_no_key_separator() {
    let error = refusal("---\ntitle A\n---\n");
    assert_eq!(error.code(), "malformed_frontmatter");
    match error {
        Error::MalformedFrontmatter { line, .. } => assert_eq!(line, 2),
        other => panic!("expected a malformed line, found {other:?}"),
    }
}

#[test]
fn refuses_a_value_with_no_space_after_the_colon() {
    assert_eq!(
        refusal("---\ntitle:A\n---\n").code(),
        "malformed_frontmatter"
    );
}

#[test]
fn refuses_a_nested_mapping() {
    assert_eq!(
        refusal("---\ntitle: A\n  owner: B\n---\n").code(),
        "malformed_frontmatter"
    );
}

#[test]
fn refuses_an_item_with_no_key_above_it() {
    assert_eq!(
        refusal("---\n  - orphan\n---\n").code(),
        "malformed_frontmatter"
    );
    assert_eq!(
        refusal("---\ntitle: A\n\n  - orphan\n---\n").code(),
        "malformed_frontmatter"
    );
}

#[test]
fn refuses_an_item_that_is_not_indented() {
    assert_eq!(
        refusal("---\ntags:\n- policy\n---\n").code(),
        "malformed_frontmatter"
    );
}

#[test]
fn refuses_a_nested_mapping_inside_a_list() {
    assert_eq!(
        refusal("---\ntags:\n  - name: policy\n---\n").code(),
        "malformed_frontmatter"
    );
}

#[test]
fn refuses_a_scalar_that_also_carries_items() {
    assert_eq!(
        refusal("---\ntitle: A\n  - B\n---\n").code(),
        "malformed_frontmatter"
    );
}

#[test]
fn refuses_the_shorthands_this_subset_does_not_accept() {
    for value in ["[a, b]", "{a: b}", "|", ">", "&anchor", "*alias", "!tag"] {
        let text = format!("---\ntitle: {value}\n---\n");
        assert_eq!(
            refusal(&text).code(),
            "malformed_frontmatter",
            "{value} should be refused"
        );
    }
}

#[test]
fn refuses_an_undefined_escape() {
    assert_eq!(
        refusal("---\ntitle: \"a \\q b\"\n---\n").code(),
        "malformed_frontmatter"
    );
}

#[test]
fn refuses_text_after_a_closing_quote() {
    assert_eq!(
        refusal("---\ntitle: \"a\" b\n---\n").code(),
        "malformed_frontmatter"
    );
    assert_eq!(
        refusal("---\ntitle: 'a' b\n---\n").code(),
        "malformed_frontmatter"
    );
    assert_eq!(
        refusal("---\ntitle: \"unclosed\n---\n").code(),
        "malformed_frontmatter"
    );
}

#[test]
fn refuses_a_key_written_twice() {
    let error = refusal("---\ntitle: A\ntitle: B\n---\n");
    assert_eq!(error.code(), "duplicate_key");
    assert_eq!(
        error,
        Error::DuplicateKey {
            key: "title".to_owned(),
            first_line: 2,
            second_line: 3,
        }
    );
}

#[test]
fn refuses_a_key_name_that_is_not_a_token() {
    assert_eq!(
        refusal("---\nti tle: A\n---\n").code(),
        "malformed_frontmatter"
    );
}
