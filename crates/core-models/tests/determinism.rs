//! Determinism, and the two promises about the caller's values: the same inputs give the same
//! answer, and the inputs are still the caller's when the call returns.

mod support;

use core_models::{CompositeKey, Event, Map, Node, Profile, Registry, Spec, Value};
use support::{object, text_map};

fn profile() -> Profile {
    Profile::neutral()
}

fn content() -> Map {
    object(vec![
        (
            "id",
            Value::text("urn:diverge:core.state:record:k8s.deployment.prod"),
        ),
        ("attributedTo", Value::text("@ops:hub.example")),
        (
            "spec",
            Value::Object(object(vec![
                (
                    "parameters",
                    Value::Object(text_map(vec![("replicas", "3")])),
                ),
                ("dependencies", Value::Array(vec![Value::text("x")])),
            ])),
        ),
        ("status", Value::Object(text_map(vec![("phase", "ready")]))),
        ("zextra", Value::Int(1)),
    ])
}

fn event() -> Event {
    // The previous content differs in its status, so this event is an update and every matching
    // handler receives `Update`.
    let previous = object(vec![
        (
            "id",
            Value::text("urn:diverge:core.state:record:k8s.deployment.prod"),
        ),
        ("attributedTo", Value::text("@ops:hub.example")),
        (
            "status",
            Value::Object(text_map(vec![("phase", "pending")])),
        ),
    ]);
    Event::new(
        "$e",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_state_key("k8s:deployment:prod")
    .with_previous_content(previous)
    .with_content(content())
}

fn registry() -> Registry {
    let mut registry = Registry::new();
    registry.register("k8s:*", "Cluster", 20);
    registry.register("k8s:deployment:*", "Deployment", 10);
    registry.register("*", "Audit", -100);
    registry
}

#[test]
fn the_same_record_renders_the_same_bytes() {
    let build = || {
        Node::new(
            "urn:diverge:core.state:record:k8s.deployment.prod",
            "@ops:hub.example",
            &profile(),
        )
        .expect("built")
        .with_published("2026-09-01T12:00:00+00:00")
        .with_spec(Spec {
            parameters: text_map(vec![("a", "1")]),
            ..Spec::new()
        })
        .with_status(text_map(vec![("phase", "ready")]))
    };
    let first = build().canonical_json();
    let second = build().canonical_json();
    let third = build().canonical_json();
    assert_eq!(first, second);
    assert_eq!(second, third);
}

#[test]
fn the_same_event_and_registry_give_the_same_plan() {
    let first = registry().plan(&event(), &profile());
    let second = registry().plan(&event(), &profile());
    assert_eq!(first, second);
    assert_eq!(first.steps(), second.steps());
    assert_eq!(first.result(), second.result());
}

#[test]
fn a_key_does_not_change_what_it_was_parsed_from() {
    let original = " K8S : Deployment : Prod ";
    let key = CompositeKey::parse(original).expect("parses");
    assert!(key.matches("k8s:*"));
    assert_eq!(key.to_state_key("::"), "k8s::deployment::prod");
    assert_eq!(
        CompositeKey::parse(original).expect("parses"),
        key,
        "parsing the same text twice gives the same key"
    );
}

#[test]
fn the_diff_does_not_change_the_content_it_reads() {
    let previous = content();
    let current = content();
    let before = (previous.clone(), current.clone());
    let diff = core_models::StateTransitionDiff::compute(Some(&previous), Some(&current));
    assert!(!diff.is_updated);
    assert_eq!(previous, before.0);
    assert_eq!(current, before.1);
}

#[test]
fn reading_a_record_does_not_change_the_document() {
    let document = Value::Object(content());
    let before = document.clone();
    let node = Node::from_value(&document, &profile()).expect("parses");
    assert_eq!(document, before);
    assert_eq!(
        node.id(),
        "urn:diverge:core.state:record:k8s.deployment.prod"
    );
}

#[test]
fn routing_does_not_change_the_event_or_the_registry() {
    let event = event();
    let event_before = event.clone();
    let registry = registry();
    let registry_before = registry.clone();
    let _ = registry.plan(&event, &profile());
    assert_eq!(event, event_before);
    assert_eq!(registry, registry_before);
}

// The plan is a sequence: the handlers come back in the registry's order, and the order is what the
// caller runs them in.
#[test]
fn the_plan_keeps_the_registry_order() {
    let routing = registry().plan(&event(), &profile());
    let handlers: Vec<&str> = routing.steps().iter().map(|step| step.handler()).collect();
    assert_eq!(handlers, vec!["Cluster", "Deployment", "Audit"]);
    assert!(
        routing
            .steps()
            .iter()
            .all(|step| step.hook() == core_models::Hook::Update)
    );
}
