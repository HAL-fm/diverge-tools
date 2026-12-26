//! Shared fixtures: a declared schema, a declared namespace, and one document.
//!
//! Compiled into each test binary, so an item used by only one of them looks dead to the others; the
//! whole module is test scaffolding and none of it ships.

#![allow(dead_code)]

use knowledge_gate::{KeyDecl, Kind, Location, Namespace, Schema};

/// The namespace prefix the fixtures declare. Nothing in the crate knows it.
pub const PREFIX: &str = "urn:example:docs:";

/// A document that satisfies every rule the crate has.
pub const DOCUMENT: &str = "---
title: Retention policy
owner: urn:example:docs:team/records
tags:
  - policy
  - retention
cites:
  - urn:example:docs:doc-2
revision: 3
---

# Retention policy

See [the siblings](siblings.md#scope) and [the index](../index.md).
";

/// The schema the fixtures declare.
pub fn schema() -> Schema {
    Schema::new(vec![
        KeyDecl::required("title", Kind::Text),
        KeyDecl::required("owner", Kind::Reference),
        KeyDecl::optional("cites", Kind::ReferenceList),
        KeyDecl::optional("tags", Kind::TextList),
        KeyDecl::optional("revision", Kind::Integer),
        KeyDecl::optional("published", Kind::Boolean),
    ])
    .expect("the fixture schema")
}

/// The namespace the fixtures declare.
pub fn namespace() -> Namespace {
    Namespace::single(PREFIX).expect("the fixture namespace")
}

/// The location of the fixture document.
pub fn location() -> Location {
    Location::new("docs/policy/retention.md").expect("the fixture location")
}

/// A document with a given body, and a block that satisfies the fixture schema.
pub fn document_with(body: &str) -> String {
    format!("---\ntitle: Retention policy\nowner: urn:example:docs:team/records\n---\n{body}")
}
