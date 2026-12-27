//! The reference's two factory tests, ported, plus the registry rules they depend on.
//!
//! Source: `tests/test_factory.py`. The reference's two tests share one process-wide registry
//! (`_registry`, factory.py L86) and have to reset it between tests; here a registry is a value, so
//! each test builds its own and nothing leaks.

mod support;

use core_models::{
    CompositeKey, DispatchResult, Error, Event, Hook, Map, Profile, Registry, Routing,
    StateTransitionDiff, Validity, Value,
};
use support::{object, strings};

fn profile() -> Profile {
    Profile::neutral()
}

fn node_content(state_key: &str) -> Map {
    object(vec![
        (
            "id",
            Value::text(format!("urn:diverge:core.state:record:{state_key}")),
        ),
        ("attributedTo", Value::text("@ops:hub.example")),
        (
            "spec",
            Value::Object(object(vec![(
                "source_repo",
                Value::text("https://git.example/db.git"),
            )])),
        ),
    ])
}

// ported: test_factory.py::TestFactoryAndDispatcher::test_handler_registration_and_matching
// (CompositeKeyHandlerFactory.register L88, get_handlers L108)
#[test]
fn handler_registration_and_matching() {
    let mut registry = Registry::new();
    registry.register("test:service:*", "ServiceHandler", 100);

    let matching = CompositeKey::parse("test:service:api").expect("parses");
    assert!(
        registry
            .handlers(&matching)
            .iter()
            .any(|name| name == "ServiceHandler")
    );

    let other = CompositeKey::parse("other:service:api").expect("parses");
    assert!(
        !registry
            .handlers(&other)
            .iter()
            .any(|name| name == "ServiceHandler")
    );
}

// ported: test_factory.py::TestFactoryAndDispatcher::test_dispatcher_create_flow
// (StateEventDispatcher.dispatch, factory.py L144)
#[test]
fn dispatcher_create_flow() {
    let mut registry = Registry::new();
    registry.register("test:infra:*", "TestHandler", 0);

    let event = Event::new(
        "$evt_test_1",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_state_key("test:infra:database")
    .with_content(node_content("test.infra.database"));

    let routing = registry.plan(&event, &profile());
    let result = routing.result();

    assert!(result.is_success());
    assert!(result.executed().iter().any(|name| name == "TestHandler"));
    assert_eq!(routing.steps().len(), 1);
    assert_eq!(
        routing.steps().first().map(|step| step.hook()),
        Some(Hook::Create)
    );
}

// The reference's registry is a class attribute, sorted by priority descending with a stable sort
// (factory.py L86, L103-106), and it never deduplicates. Pinned here because the port keeps those
// three rules while replacing the shared list with a value.
#[test]
fn registry_order_is_priority_then_registration_and_duplicates_are_kept() {
    let mut registry = Registry::new();
    registry.register("k8s:*", "H1", 0);
    registry.register("k8s:deployment:*", "H2", 10);
    registry.register("*", "H3", 0);
    registry.register("k8s:deployment:prod", "H1", 10);

    let key = CompositeKey::parse("k8s:deployment:prod").expect("parses");
    assert_eq!(registry.handlers(&key), strings(&["H2", "H1", "H1", "H3"]));

    let priorities: Vec<i32> = registry.entries().iter().map(|e| e.priority()).collect();
    assert_eq!(priorities, vec![10, 10, 0, 0]);
}

// The reference sorts a registry once per registration, so a later registration does not reorder an
// earlier tie; and a handler registered twice really does match twice, which is why `H1` appears in
// the list above.
#[test]
fn a_duplicate_registration_matches_twice() {
    let mut registry = Registry::new();
    registry.register("k8s:*", "H1", 5);
    registry.register("k8s:*", "H1", 5);
    let key = CompositeKey::parse("k8s:deployment:prod").expect("parses");
    assert_eq!(registry.handlers(&key), strings(&["H1", "H1"]));
}

// A plan of an event of another type is not routed at all: success, no handlers, no diff
// (dispatch, factory.py L146-153).
#[test]
fn another_event_type_is_not_routed() {
    let mut registry = Registry::new();
    registry.register("*", "H1", 0);
    let event = Event::new("$e", "other.event", "!room:hub.example", "@ops:hub.example")
        .with_state_key("k8s:deployment:prod")
        .with_content(node_content("k8s.deployment.prod"));

    let routing = registry.plan(&event, &profile());
    let result: DispatchResult = routing.result();
    assert!(result.is_success());
    assert!(result.executed().is_empty());
    assert_eq!(result.diff(), &StateTransitionDiff::none());
    assert!(routing.key().is_none());
    assert!(routing.error().is_none());
}

// An unparsable or missing state key is a failure naming the key, with the reference's exact
// message (dispatch, factory.py L155-164). `None` renders as the text `None`, because the reference
// formats the field rather than testing it.
#[test]
fn an_unparsable_state_key_is_named_in_the_failure() {
    let mut registry = Registry::new();
    registry.register("*", "H1", 0);
    let expected = "Cannot parse composite key from state_key 'singleword'";
    let event = Event::new(
        "$e",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_state_key("singleword")
    .with_content(node_content("a.b"));
    let result = registry.plan(&event, &profile()).result();
    assert!(!result.is_success());
    assert_eq!(result.error().map(|error| error.message()), Some(expected));
    assert!(result.executed().is_empty());

    let missing = Event::new(
        "$e",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_content(node_content("a.b"));
    let result = registry.plan(&missing, &profile()).result();
    assert!(!result.is_success());
    assert_eq!(
        result.error().map(|error| error.message()),
        Some("Cannot parse composite key from state_key 'None'")
    );
}

/// A handler that refuses an event, and one that accepts.
struct Refuses<'a>(&'a str);

impl Validity for Refuses<'_> {
    fn validate(&self, handler: &str, _event: &Event) -> bool {
        handler != self.0
    }
}

// A handler whose validation says no is skipped and not recorded (dispatch, factory.py L176-178).
#[test]
fn a_refusing_handler_is_skipped_and_not_recorded() {
    let mut registry = Registry::new();
    registry.register("k8s:*", "Keeps", 10);
    registry.register("k8s:*", "Refuses", 5);
    let event = Event::new(
        "$e",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_state_key("k8s:deployment:prod")
    .with_content(node_content("k8s.deployment.prod"));

    let routing = registry.plan_with(&event, &profile(), &Refuses("Refuses"));
    assert_eq!(routing.skipped(), strings(&["Refuses"]));
    assert_eq!(routing.recorded(), strings(&["Keeps"]));
    assert_eq!(routing.result().executed(), strings(&["Keeps"]));
}

// A handler that fails reports success false with the handlers that completed before it, and the
// failing handler is not among them: the reference appends the name after the hook returns
// (factory.py L196, L205-214).
#[test]
fn a_failing_handler_is_not_in_the_executed_list() {
    let mut registry = Registry::new();
    registry.register("k8s:*", "First", 20);
    registry.register("k8s:*", "Second", 10);
    registry.register("k8s:*", "Third", 0);
    let event = Event::new(
        "$e",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_state_key("k8s:deployment:prod")
    .with_content(node_content("k8s.deployment.prod"));

    let routing: Routing = registry.plan(&event, &profile());
    let failure = Error::new(core_models::Code::InvalidNodeShape, "handler blew up");
    let result = routing.fail_at("Second", failure);
    assert!(!result.is_success());
    assert_eq!(result.executed(), strings(&["First"]));
    assert_eq!(
        result.error().map(|error| error.message()),
        Some("handler blew up")
    );
    assert!(result.key().is_some());
}
