//! The reference's twelve model tests, ported.
//!
//! Source: `tests/test_models.py` (twelve tests: five for the composite key, three for the node,
//! three for the state diff and one for the event). The symbol under test is named with the line it
//! starts on in `core/models.py`; the deployment vocabulary in the fixtures is replaced by the
//! neutral profile's, which is the only change, and every assertion is the reference's.

mod support;

use core_models::{
    CompositeKey, Context, Event, Map, Node, NodeType, Profile, Signature, Spec,
    StateTransitionDiff, Value,
};
use support::{get, object, text_at};

fn profile() -> Profile {
    Profile::neutral()
}

// ported: test_models.py::TestCompositeKey::test_parse_colon_delimited (CompositeKey.from_str, L62)
#[test]
fn parse_colon_delimited() {
    let key = CompositeKey::parse("k8s:cluster:prod").expect("parses");
    assert_eq!(key.domain(), "k8s");
    assert_eq!(key.resource_type(), "cluster");
    assert_eq!(key.instance(), Some("prod"));
    assert_eq!(key.to_state_key(":"), "k8s:cluster:prod");
    assert_eq!(key.to_state_key("::"), "k8s::cluster::prod");
}

// ported: test_models.py::TestCompositeKey::test_parse_double_colon_delimited (from_str, L62)
#[test]
fn parse_double_colon_delimited() {
    let key = CompositeKey::parse("component::subcomponent::env-staging").expect("parses");
    assert_eq!(key.domain(), "component");
    assert_eq!(key.resource_type(), "subcomponent");
    assert_eq!(key.instance(), Some("env-staging"));
}

// ported: test_models.py::TestCompositeKey::test_parse_two_parts (from_str, L62)
#[test]
fn parse_two_parts() {
    let key = CompositeKey::parse("infra:repo").expect("parses");
    assert_eq!(key.domain(), "infra");
    assert_eq!(key.resource_type(), "repo");
    assert_eq!(key.instance(), None);
    assert_eq!(key.to_state_key("::"), "infra::repo");
}

// ported: test_models.py::TestCompositeKey::test_pattern_matching (CompositeKey.matches, L101)
#[test]
fn pattern_matching() {
    let key = CompositeKey::parse("k8s:deployment:prod-api").expect("parses");
    assert!(key.matches("k8s:*"));
    assert!(key.matches("k8s:deployment:*"));
    assert!(key.matches("*:deployment:*"));
    assert!(key.matches("*"));
    assert!(!key.matches("infra:*"));
    assert!(!key.matches("k8s:service:*"));
}

// ported: test_models.py::TestCompositeKey::test_invalid_keys (from_str, L70-93)
#[test]
fn invalid_keys() {
    let empty = CompositeKey::parse("").expect_err("refused");
    assert_eq!(empty.message(), "Composite key string cannot be empty");
    let word = CompositeKey::parse("singleword").expect_err("refused");
    assert!(
        word.message()
            .starts_with("Invalid composite key format 'singleword'")
    );
}

// ported: test_models.py::test_activitypub_serialization (the node model, L168)
#[test]
fn activitypub_serialization() {
    let spec = Spec {
        source_repo: Some("https://git.example/org/repo.git".to_string()),
        artifact_repo: Some("oci://registry.example/artifacts".to_string()),
        signing_key: Some("signing-key-1".to_string()),
        assumable_role: Some("realm:deployer".to_string()),
        parameters: object(vec![("replicas", Value::Int(3))]),
        dependencies: Vec::new(),
        extra: Map::new(),
    };
    let signature = Signature::new("signing-key-1", "sig:v1:placeholder", &profile());
    let node = Node::new(
        "diverge://hub.example/room/!room:hub.example/state/diverge.node/record::app::prod",
        "@ops:hub.example",
        &profile(),
    )
    .expect("built")
    .with_spec(spec)
    .with_signature(signature);

    let document = node.to_value();
    assert_eq!(
        text_at(&document, &["@context"]),
        Some("https://www.w3.org/ns/activitystreams")
    );
    assert_eq!(text_at(&document, &["type"]), Some("Object"));
    assert!(text_at(&document, &["id"]).is_some_and(|id| id.starts_with("diverge://")));
    assert_eq!(
        text_at(&document, &["attributedTo"]),
        Some("@ops:hub.example")
    );
    assert_eq!(
        text_at(&document, &["spec", "source_repo"]),
        Some("https://git.example/org/repo.git")
    );
    assert_eq!(
        text_at(&document, &["signature", "value"]),
        Some("sig:v1:placeholder")
    );
}

// ported: test_models.py::test_canonical_json_determinism (canonical_json, L339)
#[test]
fn canonical_json_determinism() {
    let first = object(vec![("b", Value::Int(2)), ("a", Value::Int(1))]);
    let second = object(vec![("a", Value::Int(1)), ("b", Value::Int(2))]);
    let one = Node::new(
        "diverge://hub.example/room/!room:hub.example/state/diverge.node/k8s::app::prod",
        "@ops:hub.example",
        &profile(),
    )
    .expect("built")
    .with_spec(Spec {
        parameters: first,
        ..Spec::new()
    });
    let two = Node::new(
        "diverge://hub.example/room/!room:hub.example/state/diverge.node/k8s::app::prod",
        "@ops:hub.example",
        &profile(),
    )
    .expect("built")
    .with_spec(Spec {
        parameters: second,
        ..Spec::new()
    });
    assert_eq!(one.canonical_json(), two.canonical_json());
}

// ported: test_models.py::test_parse_id (parse_id, L320)
#[test]
fn parse_id() {
    let node = Node::new(
        "diverge://hub.example/room/!room_abc:hub.example/state/diverge.node/k8s::cluster::prod",
        "@ops:hub.example",
        &profile(),
    )
    .expect("built");
    let (server, room, state_key) = node.parse_locator(&profile()).expect("parses");
    assert_eq!(server, "hub.example");
    assert_eq!(room, "!room_abc:hub.example");
    assert_eq!(state_key, "k8s::cluster::prod");
}

// The reference reads `self.matrixUri or self.id` (models.py L453). An empty string is falsy there,
// so a record that carries `locator: ""` parses its identity rather than being parsed as a locator.
#[test]
fn an_empty_locator_falls_back_to_the_identity() {
    let identity =
        "diverge://hub.example/room/!room_abc:hub.example/state/diverge.node/k8s::cluster::prod";
    let node = Node::new(identity, "@ops:hub.example", &profile())
        .expect("built")
        .with_locator("");
    let (server, room, state_key) = node.parse_locator(&profile()).expect("parses");
    assert_eq!(server, "hub.example");
    assert_eq!(room, "!room_abc:hub.example");
    assert_eq!(state_key, "k8s::cluster::prod");

    // A locator that is not empty is used as given, not replaced by the identity.
    let other = Node::new(identity, "@ops:hub.example", &profile())
        .expect("built")
        .with_locator("diverge://other.example/room/!r2/state/diverge.node/k::n");
    let (server, _, _) = other.parse_locator(&profile()).expect("parses");
    assert_eq!(server, "other.example");
}

// ported: test_models.py::TestStateTransitionDiff::test_diff_created (compute, L370)
#[test]
fn diff_created() {
    let current = object(vec![(
        "spec",
        Value::Object(object(vec![("replicas", Value::Int(1))])),
    )]);
    let diff = StateTransitionDiff::compute(None, Some(&current));
    assert!(diff.is_created);
    assert!(!diff.is_updated);
    assert!(!diff.is_deleted);
}

// ported: test_models.py::TestStateTransitionDiff::test_diff_updated (compute, L370)
#[test]
fn diff_updated() {
    let previous = object(vec![
        (
            "spec",
            Value::Object(object(vec![("replicas", Value::Int(1))])),
        ),
        ("status", Value::text("running")),
    ]);
    let current = object(vec![
        (
            "spec",
            Value::Object(object(vec![("replicas", Value::Int(3))])),
        ),
        ("status", Value::text("running")),
    ]);
    let diff = StateTransitionDiff::compute(Some(&previous), Some(&current));
    assert!(diff.is_updated);
    assert!(diff.spec_changed);
    assert!(diff.modified_keys.iter().any(|name| name == "spec"));
}

// ported: test_models.py::TestStateTransitionDiff::test_diff_deleted (compute, L370)
#[test]
fn diff_deleted() {
    let previous = object(vec![(
        "spec",
        Value::Object(object(vec![("replicas", Value::Int(1))])),
    )]);
    let diff = StateTransitionDiff::compute(Some(&previous), None);
    assert!(diff.is_deleted);
}

// ported: test_models.py L134-157, the event model reads a node out of its content
#[test]
fn event_is_a_node() {
    let content = object(vec![
        (
            "@context",
            Value::text("https://www.w3.org/ns/activitystreams"),
        ),
        ("type", Value::text("Object")),
        (
            "id",
            Value::text(
                "diverge://hub.example/room/!room:hub.example/state/diverge.node/k8s:cluster:prod",
            ),
        ),
        ("attributedTo", Value::text("@ops:hub.example")),
        (
            "spec",
            Value::Object(object(vec![(
                "source_repo",
                Value::text("https://git.example/repo.git"),
            )])),
        ),
    ]);
    let event = Event::new(
        "$evt123",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_state_key("k8s:cluster:prod")
    .with_content(content);

    assert!(event.is_node_event(&profile()));
    let key = event.composite_key().expect("parses");
    assert_eq!(key.domain(), "k8s");
    let node = event.node(&profile()).expect("parses");
    assert_eq!(
        node.spec().source_repo.as_deref(),
        Some("https://git.example/repo.git")
    );
    // The two fields the port adds no rule for, checked so the fixture stays honest.
    assert_eq!(node.node_type(), NodeType::Object);
    assert_eq!(
        node.context(),
        &Context::One("https://www.w3.org/ns/activitystreams".to_string())
    );
    assert!(get(&node.to_value(), &["spec", "source_repo"]).is_some());
}
