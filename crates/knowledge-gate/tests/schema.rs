//! The schema as data: required keys, declared types, and a refusal for everything else.

mod support;

use knowledge_gate::frontmatter::extract;
use knowledge_gate::{Error, FieldValue, Fields, KeyDecl, Kind, Schema};

/// The values of the fixture document, refused when its block does not satisfy the schema.
fn fields(text: &str) -> Result<Fields, Error> {
    let frontmatter = extract(text)?;
    support::schema().validate(&frontmatter)
}

/// Validate a block that declares one key of one kind, so a type is exercised on its own.
fn one(kind: Kind, block: &str) -> Result<Fields, Error> {
    let schema = Schema::new(vec![KeyDecl::required("value", kind)]).expect("a one-key schema");
    let frontmatter = extract(&format!("---\n{block}\n---\n"))?;
    schema.validate(&frontmatter)
}

#[test]
fn a_required_key_that_is_absent_is_refused() {
    let error = fields("---\ntitle: A\n---\n").expect_err("owner is required");
    assert_eq!(
        error,
        Error::MissingField {
            key: "owner".to_owned()
        }
    );
}

#[test]
fn an_optional_key_that_is_absent_has_no_value_and_no_default() {
    let fields = fields("---\ntitle: A\nowner: urn:example:docs:team/records\n---\n")
        .expect("the required keys");
    assert_eq!(fields.get("revision"), None);
    assert_eq!(
        fields.integer("revision"),
        Err(Error::MissingField {
            key: "revision".to_owned()
        })
    );
    assert_eq!(
        fields.text("published"),
        Err(Error::MissingField {
            key: "published".to_owned()
        })
    );
    assert_eq!(fields.keys().collect::<Vec<&str>>(), ["owner", "title"]);
}

#[test]
fn every_declared_type_is_read_back() {
    let fields = fields(
        "---\ntitle: A\nowner: urn:example:docs:team/records\ntags:\n  - a\n  - b\nrevision: \
         -7\npublished: true\n---\n",
    )
    .expect("every type");
    assert_eq!(fields.text("title"), Ok("A"));
    assert_eq!(
        fields.texts("tags"),
        Ok(&["a".to_owned(), "b".to_owned()][..])
    );
    assert_eq!(fields.integer("revision"), Ok(-7));
    assert_eq!(fields.boolean("published"), Ok(true));
    assert_eq!(fields.len(), 5);
    assert!(!fields.is_empty());
}

#[test]
fn an_accessor_for_the_wrong_kind_says_which_kind_it_found() {
    let fields = one(Kind::Integer, "value: 3").expect("an integer");
    let error = fields.text("value").expect_err("not text");
    assert_eq!(error.code(), "wrong_type");
    match error {
        Error::WrongType {
            key,
            line,
            expected,
            found,
        } => {
            assert_eq!(key, "value");
            assert_eq!(line, None);
            assert_eq!(expected, "text");
            assert_eq!(found, "integer");
        }
        other => panic!("expected a wrong type, found {other:?}"),
    }
}

#[test]
fn a_null_is_a_value_of_no_type_and_is_refused_everywhere() {
    for kind in Kind::ALL {
        let error = one(kind, "value:").expect_err("a null is not a value");
        assert_eq!(error.code(), "wrong_type", "{kind:?} accepted a null");
    }
}

#[test]
fn an_empty_scalar_is_refused() {
    let error = one(Kind::Text, "value: \"\"").expect_err("an empty text");
    assert_eq!(error.code(), "wrong_type");
    match error {
        Error::WrongType {
            key,
            line,
            expected,
            found,
        } => {
            assert_eq!(key, "value");
            assert_eq!(line, Some(2));
            assert_eq!(expected, "text");
            assert_eq!(found, "an empty scalar");
        }
        other => panic!("expected a wrong type, found {other:?}"),
    }
}

#[test]
fn a_list_where_a_scalar_belongs_is_refused() {
    assert_eq!(
        one(Kind::Text, "value:\n  - A").expect_err("text").code(),
        "wrong_type"
    );
    assert_eq!(
        one(Kind::Integer, "value:\n  - 3")
            .expect_err("integer")
            .code(),
        "wrong_type"
    );
}

#[test]
fn a_scalar_where_a_list_belongs_is_refused() {
    assert_eq!(
        one(Kind::TextList, "value: policy")
            .expect_err("a list")
            .code(),
        "wrong_type"
    );
    assert_eq!(
        one(Kind::ReferenceList, "value: urn:example:docs:a")
            .expect_err("a list")
            .code(),
        "wrong_type"
    );
}

#[test]
fn an_integer_that_is_not_a_decimal_is_refused() {
    for block in ["three", "1.5", "0x10", "1e3", "+ 1"] {
        let error = one(Kind::Integer, &format!("value: {block}")).expect_err("not an integer");
        assert_eq!(error.code(), "wrong_type", "{block:?} should be refused");
    }
}

#[test]
fn a_boolean_that_is_not_lowercase_true_or_false_is_refused() {
    for block in ["yes", "TRUE", "1", "on"] {
        let error = one(Kind::Boolean, &format!("value: {block}")).expect_err("not a boolean");
        assert_eq!(error.code(), "wrong_type", "{block:?} should be refused");
    }
}

#[test]
fn an_empty_list_item_is_refused() {
    let error = one(Kind::TextList, "value:\n  -\n  - a").expect_err("an empty item");
    assert_eq!(error.code(), "malformed_frontmatter");
}

#[test]
fn a_key_the_schema_does_not_declare_is_refused() {
    let error = fields("---\ntitle: A\nowner: urn:example:docs:team/records\nstatus: draft\n---\n")
        .expect_err("status is not declared");
    assert_eq!(
        error,
        Error::UnknownKey {
            key: "status".to_owned(),
            line: 4,
        }
    );
}

#[test]
fn an_undeclared_key_is_reported_before_a_missing_required_key() {
    let error = fields("---\nstatuss: draft\n---\n").expect_err("neither key is acceptable");
    assert_eq!(error.code(), "unknown_key");
}

#[test]
fn a_schema_with_no_keys_is_refused() {
    assert_eq!(
        Schema::new(Vec::new()).expect_err("an empty schema").code(),
        "invalid_schema"
    );
}

#[test]
fn a_key_declared_twice_makes_the_schema_ambiguous() {
    let error = Schema::new(vec![
        KeyDecl::required("title", Kind::Text),
        KeyDecl::optional("title", Kind::TextList),
    ])
    .expect_err("an ambiguous schema");
    assert_eq!(error.code(), "invalid_schema");
}

#[test]
fn a_key_name_that_is_not_a_token_is_refused() {
    for name in ["", "two words", "a:b", "a\\b"] {
        assert_eq!(
            Schema::new(vec![KeyDecl::required(name, Kind::Text)])
                .expect_err("a bad key name")
                .code(),
            "invalid_schema",
            "{name:?} should be refused"
        );
    }
}

#[test]
fn a_kind_is_read_from_the_word_a_schema_writes() {
    for kind in Kind::ALL {
        assert_eq!(Kind::parse(kind.as_str()), Ok(kind));
    }
    assert_eq!(
        Kind::parse("checkbox").expect_err("an unknown kind").code(),
        "invalid_schema"
    );
    assert!(Kind::Reference.is_reference());
    assert!(Kind::ReferenceList.is_reference());
    assert!(!Kind::TextList.is_reference());
}

#[test]
fn a_value_knows_its_own_kind() {
    assert_eq!(FieldValue::Text("a".to_owned()).kind(), Kind::Text);
    assert_eq!(
        FieldValue::Texts(vec!["a".to_owned()]).kind(),
        Kind::TextList
    );
    assert_eq!(FieldValue::Integer(1).kind(), Kind::Integer);
    assert_eq!(FieldValue::Boolean(false).kind(), Kind::Boolean);
}

#[test]
fn the_schema_reports_its_declarations_in_order() {
    let schema = support::schema();
    assert_eq!(schema.len(), 6);
    assert!(!schema.is_empty());
    assert_eq!(schema.keys()[0].name, "title");
    assert!(schema.keys()[0].required);
    assert!(
        schema
            .declaration("revision")
            .is_some_and(|decl| decl.kind == Kind::Integer)
    );
    assert!(schema.declaration("status").is_none());
}
