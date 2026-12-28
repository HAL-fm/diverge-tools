//! One test per gotcha, each pinning the reference's measured answer and the port's decision.
//!
//! The story names thirteen; gotcha 4 (the process-wide registry) is pinned in `factory.rs` beside
//! the two ported factory tests, and the rest are here.

mod support;

use core_models::{
    CompositeKey, Context, Event, Hook, Instance, Map, Node, NodeType, Profile, Registry,
    Signature, Spec, StateTransitionDiff, Value,
};
use support::{object, strings, text_map};

fn profile() -> Profile {
    Profile::neutral()
}

fn node_content(key: &str) -> Map {
    object(vec![
        (
            "id",
            Value::text(format!("urn:diverge:core.state:record:{key}")),
        ),
        ("attributedTo", Value::text("@ops:hub.example")),
    ])
}

/// The measured vectors for one key and a list of patterns that must match it.
fn assert_matches(key: &str, patterns: &[&str]) {
    let key = CompositeKey::parse(key).expect("parses");
    let shown = key.to_colon_key();
    for pattern in patterns {
        assert!(
            key.matches(pattern),
            "expected {shown:?} to match {pattern:?}"
        );
    }
}

/// The measured vectors for one key and a list of patterns that must not match it.
fn assert_does_not_match(key: &str, patterns: &[&str]) {
    let key = CompositeKey::parse(key).expect("parses");
    let shown = key.to_colon_key();
    for pattern in patterns {
        assert!(
            !key.matches(pattern),
            "expected {shown:?} not to match {pattern:?}"
        );
    }
}

// GOTCHA 1. `from_str` drops empty parts and joins the rest with `-` (models.py L83-91), so two
// different strings are one key. Kept, because that is the reference's parsing, and reported: the
// parts come back beside the key so a caller can see the collapse. This is also the crate's RED
// case: keeping the parts as a list instead of joining makes the first assertion fail.
#[test]
fn gotcha_1_trailing_parts_join_with_a_hyphen() {
    let (key, parts) = CompositeKey::parse_with_parts("a::b::c::d").expect("parses");
    assert_eq!(key.instance(), Some("c-d"));
    assert_eq!(parts, strings(&["c", "d"]));

    // The same key from a string that was written that way: it is a collision, not a parse.
    let written = CompositeKey::parse("a::b::c-d").expect("parses");
    assert_eq!(key, written);
    assert_eq!(key.to_state_key("::"), written.to_state_key("::"));

    // Empty segments are dropped, including a trailing one, so these all lose the instance.
    for (text, expected) in [("a::b::", "a::b"), ("::a::b", "a::b"), ("a:b:", "a::b")] {
        let parsed = CompositeKey::parse(text).expect("parses");
        assert_eq!(parsed.instance(), None, "{text}");
        assert_eq!(parsed.to_state_key("::"), expected, "{text}");
    }

    // More than one trailing part joins them all.
    assert_eq!(
        CompositeKey::parse("a::b::c::d")
            .expect("parses")
            .instance(),
        Some("c-d")
    );
    assert_eq!(
        CompositeKey::parse("x::y::z::w::v")
            .expect("parses")
            .instance(),
        Some("z-w-v")
    );
}

// GOTCHA 2. If `::` appears anywhere, the string is split on `::` only (models.py L73-77), so a
// single colon inside a part survives as part of that part.
#[test]
fn gotcha_2_the_delimiter_is_chosen_by_the_whole_string() {
    let key = CompositeKey::parse("a::b:c").expect("parses");
    assert_eq!((key.domain(), key.resource_type()), ("a", "b:c"));

    let key = CompositeKey::parse("a:b::c").expect("parses");
    assert_eq!((key.domain(), key.resource_type()), ("a:b", "c"));

    let key = CompositeKey::parse("a:::b").expect("parses");
    assert_eq!((key.domain(), key.resource_type()), ("a", ":b"));

    let key = CompositeKey::parse("a::b:::").expect("parses");
    assert_eq!(key.instance(), Some(":"));
}

// GOTCHA 3. A key is matched twice: once with its instance and once as `domain:resource_type`
// (models.py L109-111). So a two-part *pattern* matches a three-part key, and a two-part *key* does
// not match a pattern that asks for a third segment.
#[test]
fn gotcha_3_a_two_part_pattern_matches_a_three_part_key() {
    assert_matches(
        "k8s:deployment:prod-api",
        &[
            "k8s:*",
            "k8s:deployment:*",
            "*:deployment:*",
            "*",
            "k8s::deployment::*",
            "k8s:deployment:prod-api",
            "k8s:deploy*",
            "k8s:?eployment:*",
            "k8s:[ds]eployment:*",
            "*:prod-api",
            "*:*",
            "*:*:*",
            "k8s:*:prod-api",
            "k8s:deployment",
        ],
    );
    assert_does_not_match(
        "k8s:deployment:prod-api",
        &["infra:*", "k8s:service:*", "K8S:*", ""],
    );

    // The other direction: a two-part key has no third segment for `:*` to match.
    assert_does_not_match("k8s:deployment", &["k8s:deployment:*"]);
    assert_matches("k8s:deployment", &["k8s:deployment", "k8s:*", "*"]);
}

// GOTCHA 5. The identity and actor checks are prefix checks (models.py L240-250, L252-260): a
// prefix on its own is accepted, and so is a bare `@` for an actor. The refusal says which prefixes
// are accepted rather than pretending a shape was validated.
#[test]
fn gotcha_5_identity_and_actor_are_prefix_checks() {
    for id in [
        "urn:diverge:",
        "urn:diverge:x",
        "diverge://hub.example/room/!room:hub.example/state/diverge.node/k",
    ] {
        assert!(
            Node::new(id, "@ops:hub.example", &profile()).is_ok(),
            "{id}"
        );
    }
    for id in ["URN:DIVERGE:x", "urn:divergex:y", "https://example", ""] {
        let error = Node::new(id, "@ops:hub.example", &profile()).expect_err("refused");
        assert_eq!(error.code(), core_models::Code::InvalidIdentity, "{id}");
        assert!(error.message().starts_with("Invalid node identity"), "{id}");
    }

    for actor in [
        "diverge:participant:x",
        "diverge:participant:",
        "diverge://hub.example/user/x",
        "@u:hub.example",
        "@",
    ] {
        assert!(
            Node::new("urn:diverge:x", actor, &profile()).is_ok(),
            "{actor}"
        );
    }
    for actor in ["user:hub.example", "", "DIVERGE:PARTICIPANT:x"] {
        let error = Node::new("urn:diverge:x", actor, &profile()).expect_err("refused");
        assert_eq!(error.code(), core_models::Code::InvalidActor, "{actor}");
    }
}

// GOTCHA 6. The two locator builders disagree about the room marker: one strips `!` because it was
// used as an identity, one adds it because a locator that cannot be resolved is not a locator
// (models.py L262-267, L287-296). And the urn builder joins parts with `.`, so two part lists
// render one urn.
#[test]
fn gotcha_6_the_two_locator_builders_disagree_about_the_room_marker() {
    assert_eq!(
        Node::build_locator_legacy(&profile(), "https://hub.example/", "!room/", "k::n"),
        "diverge://hub.example/room/room/state/diverge.node/k::n"
    );
    assert_eq!(
        Node::build_locator(&profile(), "http://hub.example", "room", "k::n"),
        "diverge://hub.example/room/!room/state/diverge.node/k::n"
    );
    assert_eq!(
        Node::build_locator(&profile(), "hub.example", "!room", "k::n"),
        "diverge://hub.example/room/!room/state/diverge.node/k::n"
    );
    assert_eq!(
        Node::build_actor(&profile(), "https://hub.example", "@ops"),
        "diverge://hub.example/user/ops"
    );

    assert_eq!(
        Node::build_state_urn(&profile(), "Record", &[" Dom ", "Slug"]).expect("built"),
        "urn:diverge:core.state:record:dom.slug"
    );
    // The urn's own delimiter collapses the same way the key's does.
    assert_eq!(
        Node::build_state_urn(&profile(), "k", &["a.b", "c"]).expect("built"),
        Node::build_state_urn(&profile(), "k", &["a", "b.c"]).expect("built")
    );

    for part in ["a:b", "a/b", "a::b"] {
        let refused = Node::build_state_urn(&profile(), "k", &[part]).expect_err("refused");
        assert_eq!(refused.code(), core_models::Code::InvalidUrnPart, "{part}");
        assert_eq!(
            refused.message(),
            format!("Invalid state urn component: '{part}'")
        );
    }
    // A kind on its own is not enough, and a blank part does not count as one.
    for (kind, parts) in [("", &["x"][..]), ("k", &[][..]), ("k", &["", "  "][..])] {
        let refused = Node::build_state_urn(&profile(), kind, parts).expect_err("refused");
        assert_eq!(refused.code(), core_models::Code::EmptyUrn);
        assert_eq!(
            refused.message(),
            "A state urn needs a kind and at least one name part"
        );
    }
}

// GOTCHA 7. The record-urn parser anchors with Python's `$`, which matches before a trailing
// newline, so one trailing newline is accepted (models.py L310). Everything else about the name
// grammar is kept: lowercase, first character alphanumeric, and a dot that separates domain from
// slug.
#[test]
fn gotcha_7_a_record_urn_tolerates_one_trailing_newline() {
    let urn = "urn:diverge:core.state:record:dom.slug";
    assert_eq!(
        Node::parse_record_urn(&profile(), urn).expect("parses"),
        ("dom".to_string(), "slug".to_string())
    );
    assert_eq!(
        Node::parse_record_urn(&profile(), &format!("{urn}\n")).expect("parses"),
        ("dom".to_string(), "slug".to_string())
    );
    let two = Node::parse_record_urn(&profile(), &format!("{urn}\n\n")).expect_err("refused");
    assert_eq!(two.code(), core_models::Code::UnparsableRecordUrn);

    for bad in [
        "urn:diverge:core.state:record:.dom.slug",
        "urn:diverge:core.state:record:Dom.Slug",
        "urn:diverge:core.state:record:-dom.slug",
        "urn:diverge:core.state:other:dom.slug",
    ] {
        let error = Node::parse_record_urn(&profile(), bad).expect_err("refused");
        assert_eq!(
            error.code(),
            core_models::Code::UnparsableRecordUrn,
            "{bad}"
        );
    }
    for incomplete in [
        "urn:diverge:core.state:record:dom",
        "urn:diverge:core.state:record:dom.",
    ] {
        let error = Node::parse_record_urn(&profile(), incomplete).expect_err("refused");
        assert_eq!(error.code(), core_models::Code::IncompleteRecordUrn);
    }
    assert_eq!(
        Node::parse_record_urn(&profile(), "urn:diverge:core.state:record:dom.slug.more")
            .expect("parses"),
        ("dom".to_string(), "slug.more".to_string())
    );
}

// GOTCHA 8. The canonical form is the reference's own rule, not the workspace's shared signed-bytes
// rule: it keeps floats, keeps non-ASCII names, keeps the offset a timestamp was written with and
// keeps fields the record does not declare, and it removes exactly one name.
#[test]
fn gotcha_8_the_canonical_form_is_not_the_shared_signed_bytes_rule() {
    let mut parameters = Map::new();
    parameters.insert("ratio", Value::Float(1.5));
    parameters.insert("cl\u{e9}", Value::Int(1));
    let node = Node::new("urn:diverge:x", "@ops:hub.example", &profile())
        .expect("built")
        .with_published("2026-09-01T12:00:00+02:00")
        .with_spec(Spec {
            parameters,
            ..Spec::new()
        })
        .with_extra_field("zextra", 1)
        .with_signature(Signature::new(
            "signing-key-1",
            "sig:v1:placeholder",
            &profile(),
        ));

    let canonical = node.canonical_json();
    assert!(canonical.contains("\"ratio\":1.5"), "{canonical}");
    assert!(canonical.contains("cl\u{e9}"), "{canonical}");
    assert!(
        canonical.contains("\"published\":\"2026-09-01T12:00:00+02:00\""),
        "an offset is kept as written: {canonical}"
    );
    assert!(canonical.contains("\"zextra\":1"), "{canonical}");
    assert!(!canonical.contains("signature"), "{canonical}");
    assert!(!canonical.contains("sig:v1:placeholder"), "{canonical}");
}

// GOTCHA 9. The reference's `published` and a signature's `timestamp` default from the clock
// (models.py L217-220, L131-134), so two constructions of one record render different bytes. Here
// the caller supplies them or they are absent, and nothing reads a clock.
#[test]
fn gotcha_9_nothing_reads_a_clock() {
    let build = || {
        Node::new("urn:diverge:x", "@ops:hub.example", &profile())
            .expect("built")
            .with_signature(Signature::new(
                "signing-key-1",
                "sig:v1:placeholder",
                &profile(),
            ))
    };
    let first = build();
    let second = build();
    assert_eq!(first.canonical_json(), second.canonical_json());
    assert!(!first.canonical_json().contains("published"));
    assert_eq!(first.published(), None);
    assert_eq!(
        first
            .signature()
            .and_then(|signature| signature.timestamp.as_deref()),
        None
    );

    // The caller supplies the stamps, and they appear exactly as given.
    let stamped = build()
        .with_published("2026-09-01T12:00:00Z")
        .with_signature(
            Signature::new("signing-key-1", "sig:v1:placeholder", &profile())
                .with_timestamp("2026-09-01T12:00:00Z"),
        );
    assert!(
        stamped
            .canonical_json()
            .contains("\"published\":\"2026-09-01T12:00:00Z\"")
    );
}

// GOTCHA 10. Python compares `True == 1`, so the reference calls `{"a": 1}` to `{"a": true}` no
// change at all (models.py L404). The port compares by type and reports a change. That is a
// deliberate difference, so the reference's answer is pinned beside it rather than left implicit.
#[test]
fn gotcha_10_a_boolean_and_an_integer_of_the_same_value_are_a_change_here() {
    let previous = object(vec![("a", Value::Int(1))]);
    let current = object(vec![("a", Value::Bool(true))]);
    let diff = StateTransitionDiff::compute(Some(&previous), Some(&current));
    assert!(diff.is_updated);
    assert_eq!(diff.modified_keys, vec!["a".to_string()]);

    // reference: not updated, modified_keys [] - `True == 1` under Python equality (measured).
    assert!(!Value::Bool(true).equals(&Value::Int(1)));
    assert!(!Value::Bool(false).equals(&Value::Int(0)));

    // A different number is a change, and so is a float that is not equal to the integer.
    let other = object(vec![("a", Value::Int(2))]);
    assert!(StateTransitionDiff::compute(Some(&previous), Some(&other)).is_updated);
    let float = object(vec![("a", Value::Float(1.5))]);
    assert!(StateTransitionDiff::compute(Some(&previous), Some(&float)).is_updated);
    // `1.0` and `1` are the same number, as in Python: numbers still compare across their forms.
    let whole = object(vec![("a", Value::Float(1.0))]);
    assert!(!StateTransitionDiff::compute(Some(&previous), Some(&whole)).is_updated);
    assert!(Value::Bool(true).equals(&Value::Bool(true)));
    assert!(!Value::Bool(true).equals(&Value::Text("true".to_string())));
}

// GOTCHA 11. The reference appends a handler's name outside the lifecycle branches
// (factory.py L181-196), so a handler that received no hook is still recorded: a create whose
// content does not parse, and an event whose content equals its previous content.
#[test]
fn gotcha_11_a_handler_is_recorded_even_when_no_hook_ran() {
    let mut registry = Registry::new();
    registry.register("k8s:*", "H1", 0);

    // Created, but the content does not parse as a record.
    let unparsable = Event::new(
        "$e",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_state_key("k8s:deployment:prod")
    .with_content(text_map(vec![("unrelated", "value")]));
    let routing = registry.plan(&unparsable, &profile());
    assert!(routing.diff().is_created);
    assert!(routing.node().is_none());
    assert!(routing.steps().is_empty());
    assert_eq!(routing.recorded(), strings(&["H1"]));
    assert_eq!(routing.result().executed(), strings(&["H1"]));

    // Updated, but nothing changed.
    let content = node_content("k8s.deployment.prod");
    let unchanged = Event::new(
        "$e",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_state_key("k8s:deployment:prod")
    .with_previous_content(content.clone())
    .with_content(content);
    let routing = registry.plan(&unchanged, &profile());
    assert!(!routing.diff().is_created);
    assert!(!routing.diff().is_updated);
    assert!(!routing.diff().is_deleted);
    assert!(routing.steps().is_empty());
    assert_eq!(routing.recorded(), strings(&["H1"]));
}

// A lifecycle hook needs a parsed node, except for a delete, which always runs: the reference calls
// `on_create` and `on_update` inside `if node:` and `on_delete` outside any such test, passing the
// previous node when it parses and nothing when it does not (factory.py L181-194).
#[test]
fn a_hook_needs_a_node_except_for_a_delete() {
    let mut registry = Registry::new();
    registry.register("k8s:*", "H1", 0);

    let unparsable_update = Event::new(
        "$e",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_state_key("k8s:deployment:prod")
    .with_previous_content(node_content("k8s.deployment.prod"))
    .with_content(text_map(vec![("unrelated", "value")]));
    let routing = registry.plan(&unparsable_update, &profile());
    assert!(routing.diff().is_updated);
    assert!(routing.node().is_none());
    assert!(routing.steps().is_empty());
    assert_eq!(routing.recorded(), strings(&["H1"]));

    let deleted = Event::new(
        "$e",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_state_key("k8s:deployment:prod")
    .with_previous_content(node_content("k8s.deployment.prod"));
    let routing = registry.plan(&deleted, &profile());
    assert!(routing.diff().is_deleted);
    assert_eq!(
        routing.steps().first().map(|step| step.hook()),
        Some(Hook::Delete)
    );
    assert!(routing.previous_node().is_some());

    // The previous content does not parse, and `on_delete` still runs with nothing to hand over.
    let unparsable_delete = Event::new(
        "$e",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_state_key("k8s:deployment:prod")
    .with_previous_content(text_map(vec![("unrelated", "value")]));
    let routing = registry.plan(&unparsable_delete, &profile());
    assert!(routing.diff().is_deleted);
    assert_eq!(
        routing.steps().first().map(|step| step.hook()),
        Some(Hook::Delete)
    );
    assert!(routing.previous_node().is_none());
}

// GOTCHA 12. Handlers are effects. The crate answers the routing decision and returns it; the
// caller runs it. Every part of the decision is readable from the plan.
#[test]
fn gotcha_12_the_plan_is_returned_not_executed() {
    let mut registry = Registry::new();
    registry.register("k8s:deployment:*", "DeploymentHandler", 10);
    let event = Event::new(
        "$e",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_state_key("k8s:deployment:prod")
    .with_previous_content(node_content("k8s.deployment.prod"))
    .with_content(object(vec![
        (
            "id",
            Value::text("urn:diverge:core.state:record:k8s.deployment.prod"),
        ),
        ("attributedTo", Value::text("@ops:hub.example")),
        ("status", Value::Object(text_map(vec![("phase", "ready")]))),
    ]));

    let routing = registry.plan(&event, &profile());
    assert!(routing.diff().is_updated);
    assert_eq!(
        routing.key().map(CompositeKey::to_colon_key),
        Some("k8s:deployment:prod".to_string())
    );
    let step = routing.steps().first().expect("one step");
    assert_eq!(step.handler(), "DeploymentHandler");
    assert_eq!(step.hook(), Hook::Update);
    // The diff a handler would act on is the plan's, and the plan is a value: nothing here ran.
    assert_eq!(step.hook(), Hook::Update);
    assert_eq!(routing.result().executed(), strings(&["DeploymentHandler"]));
}

// GOTCHA 13. The deployment vocabulary is a profile: identity and actor prefixes, the urn root and
// record kind, the locator scheme and state type, the event type, the context and the signature
// type. A profile with its own vocabulary routes its own events and no others.
#[test]
fn gotcha_13_the_deployment_vocabulary_is_a_profile() {
    let custom = Profile {
        identity_prefixes: vec!["acme:".to_string()],
        actor_prefixes: vec!["acme:person:".to_string()],
        locator_scheme: "acme".to_string(),
        state_type: "acme.thing".to_string(),
        event_type: "acme.thing".to_string(),
        context_url: "https://acme.example/ns".to_string(),
        signature_type: "AcmeSignature2026".to_string(),
        urn_root: "urn:acme:platform".to_string(),
        record_kind: "article".to_string(),
    };

    let node = Node::new("acme:thing:1", "acme:person:ops", &custom).expect("built");
    assert_eq!(
        node.context(),
        &Context::One("https://acme.example/ns".to_string())
    );
    assert_eq!(
        Signature::new("k1", "v1", &custom).kind,
        "AcmeSignature2026".to_string()
    );
    assert_eq!(
        Node::build_record_urn(&custom, "Dom", "Slug").expect("built"),
        "urn:acme:platform:article:dom.slug"
    );
    assert_eq!(
        Node::parse_record_urn(&custom, "urn:acme:platform:article:dom.slug").expect("parses"),
        ("dom".to_string(), "slug".to_string())
    );

    // The neutral profile refuses the custom vocabulary, and the custom one refuses the neutral.
    assert_eq!(
        Node::new("acme:thing:1", "acme:person:ops", &profile())
            .expect_err("refused")
            .code(),
        core_models::Code::InvalidIdentity
    );
    assert_eq!(
        Node::new("urn:diverge:x", "@ops:hub.example", &custom)
            .expect_err("refused")
            .code(),
        core_models::Code::InvalidIdentity
    );

    // Routing is by the profile's event type.
    let mut registry = Registry::new();
    registry.register("*", "H1", 0);
    let custom_content = object(vec![
        ("id", Value::text("acme:thing:1")),
        ("attributedTo", Value::text("acme:person:ops")),
    ]);
    let custom_event = Event::new("$e", "acme.thing", "!room:hub.example", "acme:person:ops")
        .with_state_key("acme:thing:1")
        .with_content(custom_content);
    assert_eq!(registry.plan(&custom_event, &custom).steps().len(), 1);
    assert!(registry.plan(&custom_event, &profile()).steps().is_empty());

    // An empty prefix is skipped rather than matched, so a misconfigured profile fails closed
    // instead of accepting every string.
    let open = Profile {
        identity_prefixes: vec![String::new()],
        actor_prefixes: vec![String::new()],
        ..Profile::neutral()
    };
    assert!(!open.accepts_identity("urn:diverge:x"));
    assert!(!open.accepts_actor("@ops:hub.example"));
}

// The construct vectors: an instance that is not text is stringified and lowercased
// (`_validate_instance_id`, models.py L51-59), a blank one becomes absent, and a blank domain or
// resource type is refused. The model is frozen in the reference; here the fields are private and
// there is no setter, so a key cannot be changed after it exists.
#[test]
fn constructing_a_key_coerces_and_lowercases_as_the_reference_does() {
    let key = CompositeKey::new("k8s", "replica", Some(Instance::Integer(5))).expect("built");
    assert_eq!(key.instance(), Some("5"));
    let key = CompositeKey::new("k8s", "replica", Some(Instance::Boolean(true))).expect("built");
    assert_eq!(key.instance(), Some("true"));
    let key = CompositeKey::new("k8s", "replica", Some(Instance::Float(1.5))).expect("built");
    assert_eq!(key.instance(), Some("1.5"));
    let key = CompositeKey::new("k8s", "replica", Some(Instance::Float(2.0))).expect("built");
    assert_eq!(key.instance(), Some("2.0"));

    let key = CompositeKey::new(
        " K8S ",
        "Replica",
        Some(Instance::Text(" PROD ".to_string())),
    )
    .expect("built");
    assert_eq!(key.domain(), "k8s");
    assert_eq!(key.resource_type(), "replica");
    assert_eq!(key.instance(), Some("prod"));

    let key = CompositeKey::new("k8s", "replica", Some(Instance::Text("   ".to_string())))
        .expect("built");
    assert_eq!(key.instance(), None);

    for (domain, resource_type) in [("", "replica"), ("k8s", "  ")] {
        let error = CompositeKey::new(domain, resource_type, None).expect_err("refused");
        assert_eq!(error.code(), core_models::Code::BlankKeySegment);
        assert_eq!(error.message(), "Key segments must be non-empty strings");
    }
}

// The delimiter-only and unparsable strings, each with the reference's own message.
#[test]
fn the_parse_refusals_carry_the_reference_messages() {
    for only_delimiters in ["a::", ":", "::", "a:", ":a"] {
        let error = CompositeKey::parse(only_delimiters).expect_err("refused");
        assert_eq!(
            error.code(),
            core_models::Code::MissingKeyParts,
            "{only_delimiters}"
        );
        assert!(
            error
                .message()
                .ends_with("Needs at least domain and resource_type."),
            "{only_delimiters}"
        );
    }
    let error = CompositeKey::parse("singleword").expect_err("refused");
    assert_eq!(error.code(), core_models::Code::InvalidKeyFormat);
    assert_eq!(
        error.message(),
        "Invalid composite key format 'singleword'. Must contain ':' or '::' delimiters."
    );
    assert_eq!(
        CompositeKey::parse("").expect_err("refused").code(),
        core_models::Code::EmptyKey
    );
    // A key string of only spaces has no delimiter either, and is refused the same way.
    assert_eq!(
        CompositeKey::parse("   ").expect_err("refused").code(),
        core_models::Code::InvalidKeyFormat
    );
    // And a whitespace-padded key is stripped and lowercased.
    let key = CompositeKey::parse(" K8S : Cluster : PROD ").expect("parses");
    assert_eq!(
        (key.domain(), key.resource_type(), key.instance()),
        ("k8s", "cluster", Some("prod"))
    );
}

// The record's own defaults, which the canonical vectors depend on: the profile's context, the
// `Object` type, an empty spec with both of its collections present, and an empty status.
#[test]
fn a_record_is_built_with_the_references_defaults() {
    let node = Node::new("urn:diverge:x", "@ops:hub.example", &profile()).expect("built");
    assert_eq!(node.node_type(), NodeType::Object);
    assert_eq!(node.spec().parameters.len(), 0);
    assert_eq!(node.spec().dependencies.len(), 0);
    assert!(node.status().is_some_and(Map::is_empty));
    assert_eq!(node.locator(), None);
    assert_eq!(node.name(), None);
    assert_eq!(node.signature(), None);
    assert_eq!(
        node.canonical_json(),
        "{\"@context\":\"https://www.w3.org/ns/activitystreams\",\"attributedTo\":\"@ops:hub.example\",\"id\":\"urn:diverge:x\",\"spec\":{\"dependencies\":[],\"parameters\":{}},\"status\":{},\"type\":\"Object\"}"
    );
}

// A document that is not a record is refused with a code, and the dispatcher reads that refusal as
// an absent node rather than as an error (models.py L462-469 turns every validation failure into
// `None`).
#[test]
fn a_document_that_is_not_a_record_is_refused_with_a_code() {
    let error = Node::from_value(&Value::Object(Map::new()), &profile()).expect_err("refused");
    assert_eq!(error.code(), core_models::Code::InvalidNodeShape);
    assert_eq!(error.message(), "Document has no 'id'");

    let missing_actor = object(vec![("id", Value::text("urn:diverge:x"))]);
    let error = Node::from_value(&Value::Object(missing_actor), &profile()).expect_err("refused");
    assert_eq!(error.message(), "Document has no 'attributedTo'");

    let wrong_type = object(vec![
        ("id", Value::text("urn:diverge:x")),
        ("attributedTo", Value::text("@ops:hub.example")),
        ("type", Value::text("NotAType")),
    ]);
    let error = Node::from_value(&Value::Object(wrong_type), &profile()).expect_err("refused");
    assert_eq!(error.message(), "Unknown node type 'NotAType'");

    // The event answers absence, which is what the dispatcher branches on.
    let event = Event::new(
        "$e",
        "diverge.node",
        "!room:hub.example",
        "@ops:hub.example",
    )
    .with_state_key("k8s:deployment:prod")
    .with_content(object(vec![("unrelated", Value::text("x"))]));
    assert!(event.node(&profile()).is_none());
    assert!(event.composite_key().is_some());
}
