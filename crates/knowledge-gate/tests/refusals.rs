//! Every refusal this crate can make, the code a caller routes on, and the message it carries.

use knowledge_gate::Error;

/// Every variant, with the code it promises.
fn cases() -> Vec<(Error, &'static str)> {
    vec![
        (Error::MissingFrontmatter, "missing_frontmatter"),
        (
            Error::UnterminatedFrontmatter { opened: 1 },
            "unterminated_frontmatter",
        ),
        (
            Error::MalformedFrontmatter {
                line: 2,
                detail: "a detail".to_owned(),
            },
            "malformed_frontmatter",
        ),
        (
            Error::DuplicateKey {
                key: "title".to_owned(),
                first_line: 2,
                second_line: 3,
            },
            "duplicate_key",
        ),
        (
            Error::MissingField {
                key: "title".to_owned(),
            },
            "missing_field",
        ),
        (
            Error::UnknownKey {
                key: "status".to_owned(),
                line: 4,
            },
            "unknown_key",
        ),
        (
            Error::WrongType {
                key: "title".to_owned(),
                line: Some(2),
                expected: "text",
                found: "a list".to_owned(),
            },
            "wrong_type",
        ),
        (
            Error::InvalidSchema {
                detail: "a detail".to_owned(),
            },
            "invalid_schema",
        ),
        (
            Error::InvalidNamespace {
                detail: "a detail".to_owned(),
            },
            "invalid_namespace",
        ),
        (
            Error::InvalidLocation {
                detail: "a detail".to_owned(),
            },
            "invalid_location",
        ),
        (Error::EmptyReference { line: 5 }, "empty_reference"),
        (
            Error::MalformedLink {
                line: 5,
                detail: "a detail".to_owned(),
            },
            "malformed_link",
        ),
        (
            Error::NamespaceViolation {
                line: 5,
                target: "https://elsewhere.example/x".to_owned(),
                declared: "urn:example:docs:".to_owned(),
            },
            "namespace_violation",
        ),
        (
            Error::CrossRepoLink {
                line: 5,
                target: "../../../elsewhere/x.md".to_owned(),
                location: "docs/policy/a.md".to_owned(),
            },
            "cross_repo_link",
        ),
    ]
}

#[test]
fn every_refusal_has_a_stable_code() {
    for (error, code) in cases() {
        assert_eq!(error.code(), code, "{error:?}");
    }
}

#[test]
fn no_two_refusals_share_a_code() {
    let mut codes: Vec<&str> = cases().into_iter().map(|(error, _)| error.code()).collect();
    let count = codes.len();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), count, "two refusals share a code");
}

#[test]
fn every_message_is_one_line_of_ascii() {
    for (error, _) in cases() {
        let message = error.to_string();
        assert!(!message.is_empty(), "{error:?} has no message");
        assert!(
            message.bytes().all(|byte| (0x20..=0x7e).contains(&byte)),
            "{error:?} is not printable ASCII: {message:?}"
        );
    }
}

#[test]
fn a_message_names_the_value_it_refused() {
    for (error, _) in cases() {
        let message = error.to_string();
        match error {
            Error::DuplicateKey { key, .. }
            | Error::MissingField { key }
            | Error::UnknownKey { key, .. }
            | Error::WrongType { key, .. } => assert!(
                message.contains(&format!("{key:?}")),
                "{message:?} does not name {key:?}"
            ),
            Error::NamespaceViolation { target, .. } | Error::CrossRepoLink { target, .. } => {
                assert!(
                    message.contains(&format!("{target:?}")),
                    "{message:?} does not name {target:?}"
                )
            }
            _ => {}
        }
    }
}

#[test]
fn a_refusal_is_a_standard_error() {
    fn as_error(error: &Error) -> &dyn std::error::Error {
        error
    }
    let error = Error::MissingFrontmatter;
    assert_eq!(as_error(&error).to_string(), error.to_string());
}

#[test]
fn a_wrong_type_without_a_line_still_reads_as_a_sentence() {
    let error = Error::WrongType {
        key: "value".to_owned(),
        line: None,
        expected: "text",
        found: "integer".to_owned(),
    };
    assert!(error.to_string().contains("value"));
    assert!(!error.to_string().contains("line 0"));
}
