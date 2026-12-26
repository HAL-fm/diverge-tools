//! Translation: the four reference cases, and the edges they did not reach.
//!
//! Each ported test names the reference test it came from.

use std::collections::BTreeMap;

use canonical_json::Value;
use event_router::{EventMap, Refusal, Route};

fn table() -> EventMap {
    let mut map = EventMap::new();
    map.replace(
        "tenant.member.user.created",
        Route::new("MembershipChanged")
            .with_action("JOIN")
            .with_field("userId", "userId"),
    );
    map
}

fn payload(pairs: &[(&str, &str)]) -> BTreeMap<String, Value> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), Value::Text((*value).to_owned())))
        .collect()
}

// ported: pkg/server/eventmap_test.go::TestTranslationCarriesTheActionAndFields
#[test]
fn translation_carries_the_action_and_the_fields() {
    let data = payload(&[("userId", "user@example.test"), ("groupId", "group-1")]);
    let routed = table()
        .route("tenant.member.user.created", Some(&data))
        .expect("a route");
    assert_eq!(routed.handler, "MembershipChanged");
    assert_eq!(
        routed.action.as_deref(),
        Some("JOIN"),
        "the type implies JOIN, the emitter should not have to say it"
    );
    assert_eq!(
        routed.fields.get("userId").map(String::as_str),
        Some("user@example.test")
    );
    assert_eq!(
        routed.fields.get("groupId"),
        None,
        "this route maps one field, not two"
    );
}

// ported: pkg/server/eventmap_test.go::TestAnUnknownTypeIsLeftAlone
#[test]
fn an_unknown_type_is_refused() {
    // The reference returned `(type, false)`; the refusal is that answer with the caller's job made
    // impossible to skip.
    let data = payload(&[]);
    let refusal = table()
        .route("something.else", Some(&data))
        .expect_err("a refusal");
    assert_eq!(
        refusal,
        Refusal::Unmapped {
            event_type: "something.else".to_owned()
        }
    );
    assert_eq!(refusal.code(), "unmapped_event_type");
    assert_eq!(refusal.event_type(), Some("something.else"));
}

// ported: pkg/server/eventmap_test.go::TestAFileAddsRoutesWithoutRestatingDefaults
#[test]
fn a_table_adds_a_route_without_disturbing_another() {
    let mut map = EventMap::from_json(
        "extra.json",
        r#"{"tenant.custom.thing":{"handler":"StorageEvent","fields":{"objectId":"objectId"}}}"#,
    )
    .expect("a table");
    map.replace(
        "tenant.member.user.created",
        Route::new("MembershipChanged").with_action("JOIN"),
    );
    assert!(map.contains("tenant.custom.thing"));
    assert!(map.contains("tenant.member.user.created"));
}

// ported: pkg/server/eventmap_test.go::TestAMalformedMapFailsLoudly
#[test]
fn a_malformed_map_fails_loudly() {
    let error = EventMap::from_json("map.json", r#"{"tenant.x":{}}"#).expect_err("a refusal");
    assert_eq!(error.code(), "no_handler");
    assert!(error.to_string().contains("tenant.x"));
}

// --- edges the reference's tests did not reach -----------------------------

#[test]
fn an_empty_or_whitespace_event_type_is_refused() {
    let data = payload(&[]);
    assert_eq!(table().route("", Some(&data)), Err(Refusal::EmptyEventType));
    assert_eq!(
        table().route("   ", Some(&data)),
        Err(Refusal::EmptyEventType)
    );
    assert_eq!(
        table().route("\t\n", Some(&data)),
        Err(Refusal::EmptyEventType)
    );
    // A type that exists in the table but arrives padded is not matched: padding is a producer defect, and
    // matching it loosely would hide that the two sides spell the type differently.
    assert_eq!(
        table().route(" tenant.member.user.created", Some(&data)),
        Err(Refusal::MalformedEventType {
            found: " tenant.member.user.created".to_owned()
        })
    );
    assert_eq!(
        table()
            .route(" tenant.member.user.created", Some(&data))
            .expect_err("a refusal")
            .code(),
        "malformed_event_type"
    );
}

#[test]
fn a_required_field_is_refused_when_it_is_absent_or_blank() {
    let mut map = EventMap::new();
    map.replace(
        "tenant.example.record.created",
        Route::new("RecordsChanged")
            .with_required_field("recordId", "record_id")
            .with_field("note", "note"),
    );

    // Both present.
    let routed = map
        .route(
            "tenant.example.record.created",
            Some(&payload(&[("record_id", "r-1"), ("note", "n")])),
        )
        .expect("a route");
    assert_eq!(
        routed.fields.get("recordId").map(String::as_str),
        Some("r-1")
    );

    // The optional one absent: still a route.
    let routed = map
        .route(
            "tenant.example.record.created",
            Some(&payload(&[("record_id", "r-1")])),
        )
        .expect("a route");
    assert_eq!(routed.fields.get("note"), None);

    // The required one absent, blank, and of the wrong type: each a refusal naming both keys.
    for data in [payload(&[("note", "n")]), payload(&[("record_id", "")])] {
        match map.route("tenant.example.record.created", Some(&data)) {
            Err(refusal @ Refusal::MissingField { .. }) => {
                assert_eq!(refusal.code(), "missing_field");
                assert!(refusal.to_string().contains("recordId"), "{refusal}");
                assert!(refusal.to_string().contains("record_id"), "{refusal}");
            }
            other => panic!("expected a missing-field refusal, got {other:?}"),
        }
    }
    let mut wrong_type = payload(&[("note", "n")]);
    wrong_type.insert("record_id".to_owned(), Value::Integer(7));
    assert!(matches!(
        map.route("tenant.example.record.created", Some(&wrong_type)),
        Err(Refusal::MissingField { .. })
    ));

    // And no payload at all is a missing required field, not a pass.
    assert!(matches!(
        map.route("tenant.example.record.created", None),
        Err(Refusal::MissingField { .. })
    ));
}

#[test]
fn a_payload_cannot_choose_its_own_action() {
    // The type implies the action; a payload that says otherwise is overridden, which is the reference's
    // behaviour and the safe direction.
    let data = payload(&[("action", "LEAVE"), ("userId", "user@example.test")]);
    let routed = table()
        .route("tenant.member.user.created", Some(&data))
        .expect("a route");
    assert_eq!(routed.action.as_deref(), Some("JOIN"));

    let mut data = data;
    routed.apply(&mut data);
    assert_eq!(data.get("action"), Some(&Value::Text("JOIN".to_owned())));
}

#[test]
fn only_a_non_empty_string_is_carried() {
    let mut data = payload(&[("userId", "")]);
    data.insert("other".to_owned(), Value::Integer(7));
    let routed = table()
        .route("tenant.member.user.created", Some(&data))
        .expect("a route");
    assert!(routed.fields.is_empty(), "{:?}", routed.fields);

    let mut data = payload(&[]);
    data.insert("userId".to_owned(), Value::Bool(true));
    let routed = table()
        .route("tenant.member.user.created", Some(&data))
        .expect("a route");
    assert!(routed.fields.is_empty());
}

#[test]
fn a_route_with_no_fields_leaves_the_payload_alone() {
    let mut map = EventMap::new();
    map.replace("tenant.example.bare", Route::new("TenantLifecycleEvent"));
    let mut data = payload(&[("untouched", "kept")]);
    let routed = map
        .route_into("tenant.example.bare", &mut data)
        .expect("a route");
    assert_eq!(routed.handler, "TenantLifecycleEvent");
    assert_eq!(data, payload(&[("untouched", "kept")]));
}

#[test]
fn route_into_writes_the_reference_shape() {
    let mut data = payload(&[("userId", "user@example.test"), ("groupId", "group-1")]);
    let routed = table()
        .route_into("tenant.member.user.created", &mut data)
        .expect("a route");
    assert_eq!(routed.action.as_deref(), Some("JOIN"));
    assert_eq!(
        data,
        payload(&[
            ("userId", "user@example.test"),
            ("groupId", "group-1"),
            ("action", "JOIN")
        ])
    );
}

#[test]
fn a_refusal_writes_nothing() {
    // The overlay is returned rather than applied, so a caller can decide to route before mutating; through
    // `route_into` the decision and the write are one step, and a refusal leaves the payload untouched.
    let mut data = payload(&[("untouched", "kept")]);
    assert!(table().route_into("something.else", &mut data).is_err());
    assert_eq!(data, payload(&[("untouched", "kept")]));
}

#[test]
fn an_empty_table_refuses_every_type() {
    let map = EventMap::new();
    assert!(map.is_empty());
    assert_eq!(map.len(), 0);
    assert_eq!(map.types().count(), 0);
    assert_eq!(
        map.route("tenant.member.user.created", None)
            .expect_err("a refusal")
            .code(),
        "unmapped_event_type"
    );
}

#[test]
fn the_table_reports_what_it_holds() {
    let map = table();
    assert_eq!(map.len(), 1);
    assert_eq!(
        map.types().collect::<Vec<_>>(),
        vec!["tenant.member.user.created"]
    );
    assert!(map.get("tenant.member.user.created").is_some());
    assert!(map.get("nothing.here").is_none());
    // The table's own documentation of what a route is, in its own words.
    let route = map.get("tenant.member.user.created").expect("a route");
    assert_eq!(route.action.as_deref(), Some("JOIN"));
    assert_eq!(route.fields.len(), 1);
    assert!(!route.fields["userId"].required);
}
