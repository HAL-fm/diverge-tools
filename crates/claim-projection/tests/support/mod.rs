//! Shared fixtures: names, claims, principals and declarations, each built once.
//!
//! Everything here is synthetic. The group names, the attribute names, the sources and the subject
//! are placeholders, because the point of the crate is that none of them is compiled in: a test that
//! needed the crate's own idea of a group would mean the crate had one, and it must not.
//!
//! Compiled into each test binary, so an item used by only one of them looks dead to the others; the
//! whole module is test scaffolding and none of it ships.
#![allow(dead_code)]

use claim_projection::{
    AttestationError, Attribute, AttributeName, Claim, Group, GroupDeclaration, Held, Precedence,
    PrincipalAttestation, Projector, Qualifier, SourceId, SubjectId, Value, Whitelist,
};

pub fn group(name: &str) -> Group {
    Group::parse(name).expect("a group name")
}

pub fn attribute(name: &str) -> AttributeName {
    AttributeName::parse(name).expect("an attribute name")
}

pub fn source(name: &str) -> SourceId {
    SourceId::parse(name).expect("a source name")
}

pub fn subject() -> SubjectId {
    SubjectId::parse("urn:diverge:directory:subject:991").expect("a subject identifier")
}

pub fn qualifier(group_name: &str, attribute_name: &str) -> Qualifier {
    Qualifier::new(group(group_name), attribute(attribute_name))
}

pub fn text(value: &str) -> Value {
    Value::text(value)
}

pub fn asserted(attribute_name: &str, value: &str) -> Attribute {
    Attribute::asserted(attribute(attribute_name), text(value))
}

pub fn derived(attribute_name: &str, value: &str) -> Attribute {
    Attribute::derived(attribute(attribute_name), text(value))
}

pub fn claim(source_name: &str, group_name: &str, attributes: Vec<Attribute>) -> Claim {
    Claim::new(source(source_name), group(group_name), attributes).expect("a claim with attributes")
}

pub fn whitelist(groups: &[(&str, &[&str])]) -> Whitelist {
    let declarations: Vec<GroupDeclaration> = groups
        .iter()
        .map(|(group_name, attributes)| {
            GroupDeclaration::new(
                group(group_name),
                attributes.iter().map(|name| attribute(name)).collect(),
            )
        })
        .collect();
    Whitelist::new(declarations).expect("a whitelist")
}

pub fn precedence(sources: &[&str]) -> Precedence {
    Precedence::new(sources.iter().map(|name| source(name)).collect()).expect("a precedence")
}

pub fn projector(groups: &[(&str, &[&str])], sources: &[&str]) -> Projector {
    Projector::new(whitelist(groups), precedence(sources))
}

pub fn held(group_name: &str, attribute_name: &str, value: &str) -> Held {
    Held::new(qualifier(group_name, attribute_name), text(value))
}

/// The value projected for one attribute, when the projection carries it.
pub fn projected<'a>(
    projection: &'a claim_projection::Projection,
    group_name: &str,
    attribute_name: &str,
) -> Option<&'a Value> {
    projection.value(&group(group_name), &attribute(attribute_name))
}

/// A verified principal that holds exactly what the test says it holds.
pub struct Principal {
    items: Vec<Held>,
}

impl Principal {
    /// A principal holding these attributes.
    pub fn holding(items: Vec<Held>) -> Self {
        Self { items }
    }

    /// A principal that holds nothing: it verified, and the identity has no attributes.
    pub fn holding_nothing() -> Self {
        Self { items: Vec::new() }
    }

    /// What this principal was told it holds, for a test that wants to look.
    pub fn items(&self) -> &[Held] {
        &self.items
    }
}

impl PrincipalAttestation for Principal {
    fn held_attributes(&self, _subject: &SubjectId) -> Result<Vec<Held>, AttestationError> {
        Ok(self.items.clone())
    }
}

/// A principal whose identity could not be verified.
pub struct Unverifiable;

impl PrincipalAttestation for Unverifiable {
    fn held_attributes(&self, _subject: &SubjectId) -> Result<Vec<Held>, AttestationError> {
        Err(AttestationError::new("the directory is unreachable"))
    }
}
