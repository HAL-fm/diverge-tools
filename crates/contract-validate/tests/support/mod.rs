//! Shared fixtures: a release contract, its document, and value builders.
//!
//! Compiled into each test binary, so an item used by only one of them looks dead to the others; the
//! whole module is test scaffolding and none of it ships.

#![allow(dead_code)]

use contract_validate::{Document, Field, FieldType, Spec, Value};

/// A contract over a release: an identifier, the version number it claims and the revision.
pub fn release_spec() -> Spec {
    Spec::new(vec![
        Field::required("release_id", FieldType::Text).expect("an identifier"),
        Field::required("version_number", FieldType::Integer).expect("an identifier"),
        Field::required("revision", FieldType::Integer).expect("an identifier"),
        Field::optional("notes", FieldType::Text).expect("an identifier"),
    ])
    .expect("a non-empty spec")
}

/// A release document with the two numbers this contract relates.
pub fn release_document(version_number: i64, revision: i64) -> Document {
    Document::new(
        "release.json",
        Value::object([
            ("release_id", Value::text("chart")),
            ("version_number", Value::integer(version_number)),
            ("revision", Value::integer(revision)),
        ]),
    )
    .expect("a document")
}

/// A spec that declares every scalar key of `value` as required, with the matching type.
///
/// Used by the vector tests, where a document is built from recorded JSON and the structural layer
/// must not be the thing under test.
pub fn typed_spec_of(value: &Value) -> Spec {
    let object = value.as_object().expect("an object to declare");
    let mut fields = Vec::new();
    for (key, held) in object {
        let declared = match held {
            Value::Text(_) => FieldType::Text,
            Value::Integer(_) => FieldType::Integer,
            Value::Bool(_) => FieldType::Boolean,
            Value::List(_) => FieldType::TextList,
            Value::Object(_) | Value::Null => continue,
        };
        fields.push(Field::required(key, declared).expect("an identifier"));
    }
    Spec::new(fields).expect("a spec")
}

/// A spec that accepts `value` without constraining it further.
///
/// A document with no scalar key would need a spec with no field, which is refused; an optional
/// field the document does not carry is a spec that accepts it and says nothing.
pub fn accepting_spec_of(value: &Value) -> Spec {
    let object = value.as_object().expect("an object to declare");
    if object.is_empty() {
        return Spec::new(vec![
            Field::optional("subject", FieldType::Text).expect("an identifier"),
        ])
        .expect("a spec");
    }
    typed_spec_of(value)
}
