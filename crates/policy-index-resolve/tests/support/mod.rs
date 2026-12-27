//! Shared fixtures: neutral policy documents and a way to read a field out of one.
//!
//! Compiled into each test binary, so an item used by only one of them looks dead to the others;
//! the whole module is test scaffolding and none of it ships.

#![allow(dead_code)]

use policy_index_resolve::{PolicyDocument, Value};

/// Text, as a policy document holds it.
pub fn text(value: &str) -> Value {
    Value::text(value)
}

/// A policy document named `source` with the fields `pairs`, in the order given.
pub fn doc(source: &str, pairs: Vec<(&str, Value)>) -> PolicyDocument {
    PolicyDocument::new(source, Value::mapping(pairs))
}

/// Three policies as a deployment ships them: every source name matches its declared id.
pub fn shipped() -> Vec<PolicyDocument> {
    vec![
        doc(
            "alpha.yaml",
            vec![
                ("tenant_id", text("alpha")),
                ("organization", text("alpha-org")),
                (
                    "routing",
                    Value::mapping(vec![("default_sink", text("sink-a"))]),
                ),
            ],
        ),
        doc(
            "beta.yaml",
            vec![
                ("tenant_id", text("beta")),
                (
                    "auto_remediation",
                    Value::mapping(vec![("enabled", Value::boolean(true))]),
                ),
            ],
        ),
        doc(
            "gamma.yaml",
            vec![
                ("tenant_id", text("gamma")),
                (
                    "routing",
                    Value::mapping(vec![("default_sink", text("sink-g"))]),
                ),
            ],
        ),
    ]
}

/// The value at `path` under a document's root, when every step is a mapping that has the field.
pub fn field<'a>(document: &'a PolicyDocument, path: &[&str]) -> Option<&'a Value> {
    let mut value = document.root();
    for name in path {
        value = value.get(name)?;
    }
    Some(value)
}
