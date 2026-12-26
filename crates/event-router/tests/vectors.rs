//! The port against the reference's own answers.
//!
//! `scripts/ref-eventmap` carries the reference package — one substitution, named in the file — and runs a
//! fixed table of cases through it. `tests/vectors/reference.json` is that run. Each line below names the
//! reference's answer (asserted against the file, so a regenerated vector that changes fails the test) and
//! the port's, so a divergence is on the record instead of discovered later.
//!
//! Regenerate with:
//!     cd scripts/ref-eventmap && go run . > ../../crates/event-router/tests/vectors/reference.json

use std::collections::BTreeMap;

use canonical_json::Value;
use event_router::{EventMap, Route, TextSource};

fn vectors() -> BTreeMap<String, Value> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/reference.json");
    let text = std::fs::read_to_string(path).expect("the reference vectors");
    let value = canonical_json::from_json(&text).expect("valid json");
    let cases = match &value {
        Value::Object(map) => match map.get("cases") {
            Some(Value::Array(cases)) => cases.clone(),
            other => panic!("cases is not an array: {other:?}"),
        },
        other => panic!("the vector file is not an object: {other:?}"),
    };
    cases
        .into_iter()
        .map(|case| {
            let Value::Object(entry) = case else {
                panic!("a case is not an object")
            };
            let name = match entry.get("case") {
                Some(Value::Text(name)) => name.clone(),
                other => panic!("a case has no name: {other:?}"),
            };
            (name, Value::Object(entry))
        })
        .collect()
}

fn field<'a>(case: &'a Value, key: &str) -> Option<&'a Value> {
    match case {
        Value::Object(map) => map.get(key),
        _ => None,
    }
}

fn text<'a>(case: &'a Value, key: &str) -> &'a str {
    match field(case, key) {
        Some(Value::Text(text)) => text,
        other => panic!("{key} is not text: {other:?}"),
    }
}

fn recorded_outcome(case: &Value) -> &str {
    text(case, "outcome")
}

/// The reference's two built-in routes, supplied the way this crate takes every route: as data.
///
/// The reference hardcoded them; the port has no built-ins, so a deployment that wants the same vocabulary
/// writes this table. That is the port's whole subject, and the vectors still grade the *translation*, which
/// is what the reference's tests were about.
fn reference_table() -> EventMap {
    let mut map = EventMap::new();
    map.replace(
        "tenant.member.user.created",
        Route::new("MembershipChanged")
            .with_action("JOIN")
            .with_field("userId", "userId")
            .with_field("groupId", "groupId"),
    );
    map.replace(
        "tenant.member.user.removed",
        Route::new("MembershipChanged")
            .with_action("LEAVE")
            .with_field("userId", "userId")
            .with_field("groupId", "groupId"),
    );
    map
}

fn payload(json: &str) -> BTreeMap<String, Value> {
    match canonical_json::from_json(json).expect("a payload") {
        Value::Object(map) => map,
        other => panic!("a payload is an object: {other:?}"),
    }
}

/// Translate and apply, returning either the handler and the payload as a consumer would see it, or the
/// refusal's code.
fn route(
    map: &EventMap,
    event_type: &str,
    data: Option<BTreeMap<String, Value>>,
) -> (String, Option<BTreeMap<String, Value>>) {
    let routed = match map.route(event_type, data.as_ref()) {
        Ok(routed) => routed,
        Err(refusal) => return (refusal.code().to_owned(), None),
    };
    // A nil payload stays nil: the reference had no map to write into, and inventing one would be a
    // payload the emitter never sent.
    let Some(mut data) = data else {
        return (routed.handler.clone(), None);
    };
    routed.apply(&mut data);
    (routed.handler.clone(), Some(data))
}

/// Assert the reference's recorded answer and the payload it left behind, for a case the port reproduces.
fn matches(vectors: &BTreeMap<String, Value>, case: &str, event_type: &str, data: Option<&str>) {
    let entry = vectors
        .get(case)
        .unwrap_or_else(|| panic!("no vector {case}"));
    let recorded_handler = field(entry, "detail")
        .and_then(|detail| field(detail, "translated"))
        .map(|value| match value {
            Value::Text(text) => text.clone(),
            other => panic!("translated is not text: {other:?}"),
        })
        .unwrap_or_else(|| panic!("{case} has no translated value"));
    let recorded_data = field(entry, "detail")
        .and_then(|detail| field(detail, "data"))
        .cloned();

    assert_eq!(
        recorded_outcome(entry),
        "routed",
        "{case}: the reference did not route"
    );
    let (handler, payload) = route(&reference_table(), event_type, data.map(payload));
    assert_eq!(handler, recorded_handler, "{case}: handler differs");
    assert_eq!(
        payload.map(Value::Object),
        recorded_data,
        "{case}: the payload a consumer would see differs"
    );
}

#[test]
fn the_port_reproduces_the_reference_case_for_case() {
    let vectors = vectors();

    matches(
        &vectors,
        "created_carries_action_and_fields",
        "tenant.member.user.created",
        Some(r#"{"userId":"user@example.test","groupId":"group-1"}"#),
    );
    matches(
        &vectors,
        "removed_is_leave",
        "tenant.member.user.removed",
        Some(r#"{"userId":"user@example.test","groupId":"group-1"}"#),
    );
    matches(
        &vectors,
        "nil_data_gets_the_handler_only",
        "tenant.member.user.created",
        None,
    );
    matches(
        &vectors,
        "an_empty_source_value_is_not_copied",
        "tenant.member.user.created",
        Some(r#"{"userId":"","groupId":"group-1"}"#),
    );
    matches(
        &vectors,
        "a_non_string_source_is_not_copied",
        "tenant.member.user.created",
        Some(r#"{"userId":42,"groupId":"group-1"}"#),
    );
    matches(
        &vectors,
        "the_route_action_overwrites_the_data",
        "tenant.member.user.created",
        Some(r#"{"action":"LEAVE","userId":"user@example.test","groupId":"group-1"}"#),
    );

    // A route loaded from a document, with a field whose target name is the consumer's and whose source is
    // the emitter's.
    let renamed = EventMap::from_json(
        "rename.json",
        r#"{"tenant.custom.thing":{"handler":"StorageEvent","fields":{"objectId":"object_id"}}}"#,
    )
    .expect("a table");
    matches_extra(
        &vectors,
        "a_field_can_be_renamed",
        &renamed,
        "tenant.custom.thing",
        Some(r#"{"object_id":"obj-1","untouched":"kept"}"#),
    );

    let bare = EventMap::from_json(
        "bare.json",
        r#"{"tenant.custom.bare":{"handler":"TenantLifecycleEvent"}}"#,
    )
    .expect("a table");
    matches_extra(
        &vectors,
        "a_route_without_fields_leaves_data_alone",
        &bare,
        "tenant.custom.bare",
        Some(r#"{"untouched":"kept"}"#),
    );
}

fn matches_extra(
    vectors: &BTreeMap<String, Value>,
    case: &str,
    map: &EventMap,
    event_type: &str,
    data: Option<&str>,
) {
    let entry = vectors
        .get(case)
        .unwrap_or_else(|| panic!("no vector {case}"));
    let recorded_handler =
        match field(entry, "detail").and_then(|detail| field(detail, "translated")) {
            Some(Value::Text(text)) => text.clone(),
            other => panic!("{case}: translated is not text: {other:?}"),
        };
    let recorded_data = field(entry, "detail")
        .and_then(|detail| field(detail, "data"))
        .cloned();
    let (handler, payload) = route(map, event_type, data.map(payload));
    assert_eq!(handler, recorded_handler, "{case}: handler differs");
    assert_eq!(
        payload.map(Value::Object),
        recorded_data,
        "{case}: the payload a consumer would see differs"
    );
}

#[test]
fn an_unmapped_type_is_refused_rather_than_left_alone() {
    // The reference returned the type unchanged with `ok=false` and let its caller answer 400. The port makes
    // the refusal the only way to use the API, so it cannot be forgotten.
    let vectors = vectors();
    for (case, event_type) in [
        ("unknown_type_left_alone", "something.else"),
        ("empty_type_left_alone", ""),
        ("whitespace_type_left_alone", "   "),
    ] {
        let entry = vectors
            .get(case)
            .unwrap_or_else(|| panic!("no vector {case}"));
        assert_eq!(recorded_outcome(entry), "unmapped", "{case} moved");
        let recorded_ok = field(entry, "detail").and_then(|detail| field(detail, "ok"));
        assert_eq!(recorded_ok, Some(&Value::Bool(false)), "{case} moved");

        let (handler, payload) = route(&reference_table(), event_type, Some(payload("{}")));
        assert_eq!(payload, None, "{case}: a refusal must write nothing");
        match event_type {
            // Empty and whitespace-only are the same defect: a CloudEvents type that carries no type.
            "" | "   " => assert_eq!(handler, "empty_event_type", "{case}"),
            _ => assert_eq!(handler, "unmapped_event_type", "{case}"),
        }
    }
}

#[test]
fn the_loader_reproduces_the_reference_counts_and_refusals() {
    let vectors = vectors();

    let loaded = |case: &str| -> usize {
        let entry = vectors
            .get(case)
            .unwrap_or_else(|| panic!("no vector {case}"));
        assert_eq!(recorded_outcome(entry), "loaded", "{case} moved");
        match field(entry, "detail").and_then(|detail| field(detail, "route_count")) {
            Some(Value::Integer(count)) => usize::try_from(*count).expect("a count"),
            other => panic!("{case}: route_count is not an integer: {other:?}"),
        }
    };

    // `LoadEventMap("")` and a missing file both answer the built-in table: two routes.
    assert_eq!(loaded("an_empty_path_keeps_the_defaults"), 2);
    assert_eq!(loaded("a_missing_file_keeps_the_defaults"), 2);

    // The port has no built-in table, so "the defaults survive the overlay" becomes "earlier sources survive
    // a later one" — and a source that is absent contributes nothing.
    let base = TextSource::new(
        "base.json",
        r#"{"tenant.member.user.created":{"handler":"MembershipChanged","action":"JOIN"}}"#,
    );
    let adds = TextSource::new(
        "adds.json",
        r#"{"tenant.custom.thing":{"handler":"StorageEvent"}}"#,
    );
    let table = EventMap::load(&[&base as &dyn event_router::MapSource, &adds]).expect("a table");
    // The reference's count is three: its two built-ins plus the file's route. The port has no built-ins, so
    // the same shape is two sources contributing two routes, and the number that has to agree is the
    // *composition*: nothing lost, nothing doubled.
    assert_eq!(
        loaded("a_file_adds_routes_without_restating_the_defaults"),
        3
    );
    assert_eq!(table.len(), 2);
    assert!(table.contains("tenant.member.user.created"));
    assert!(table.contains("tenant.custom.thing"));

    // A source that is not present is not an error and changes nothing.
    let absent = TextSource::absent("absent.json");
    let unchanged =
        EventMap::load(&[&base as &dyn event_router::MapSource, &absent]).expect("a table");
    assert_eq!(unchanged, EventMap::load(&[&base]).expect("a table"));

    // An empty path and a missing file, which the reference answered with defaults, answer nothing here:
    // this crate's table is empty until a source fills it, and every lookup refuses.
    assert!(EventMap::load(&[]).expect("a table").is_empty());
}

#[test]
fn a_route_without_a_handler_is_refused_with_the_references_code() {
    let vectors = vectors();
    for case in [
        "a_route_without_a_handler_is_refused",
        "an_empty_handler_is_refused",
    ] {
        let entry = vectors
            .get(case)
            .unwrap_or_else(|| panic!("no vector {case}"));
        assert_eq!(recorded_outcome(entry), "error", "{case} moved");
        assert_eq!(
            field(entry, "detail")
                .and_then(|detail| field(detail, "error_kind"))
                .map(|value| match value {
                    Value::Text(kind) => kind.clone(),
                    other => panic!("{case}: error_kind is not text: {other:?}"),
                })
                .as_deref(),
            Some("no_handler"),
            "{case} moved"
        );
    }

    let error = EventMap::from_json("nohandler.json", r#"{"tenant.x":{}}"#).expect_err("a refusal");
    assert_eq!(error.code(), "no_handler");
    let error = EventMap::from_json("emptyhandler.json", r#"{"tenant.x":{"handler":""}}"#)
        .expect_err("a refusal");
    assert_eq!(error.code(), "no_handler");

    let entry = vectors
        .get("unparseable_json_is_refused")
        .expect("the unparseable case");
    assert_eq!(recorded_outcome(entry), "error");
    let error = EventMap::from_json("malformed.json", "{").expect_err("a refusal");
    assert_eq!(error.code(), "unparseable_mapping");
}

#[test]
fn a_file_can_no_longer_silently_re_point_a_route() {
    // The reference let a later file win by assignment. A route change that happens because two files were
    // loaded in an order nobody wrote down is the failure this refuses; re-pointing is `EventMap::replace`,
    // a line in the deployment's own code.
    let vectors = vectors();
    let entry = vectors
        .get("a_file_overrides_a_default_handler")
        .expect("the override case");
    assert_eq!(recorded_outcome(entry), "loaded");
    assert_eq!(
        field(entry, "detail").and_then(|detail| field(detail, "route_count")),
        Some(&Value::Integer(2)),
        "the reference's overlay keeps the count: one route replaced in place"
    );
    let entry = vectors
        .get("the_overriding_handler_is_the_one_that_answers")
        .expect("the override's effect");
    assert_eq!(text(entry, "outcome"), "OtherHandler");

    let base = TextSource::new(
        "base.json",
        r#"{"tenant.member.user.created":{"handler":"MembershipChanged","action":"JOIN"}}"#,
    );
    let overlay = TextSource::new(
        "override.json",
        r#"{"tenant.member.user.created":{"handler":"OtherHandler"}}"#,
    );
    let error =
        EventMap::load(&[&base as &dyn event_router::MapSource, &overlay]).expect_err("a conflict");
    assert_eq!(error.code(), "conflicting_route");

    // Agreeing sources are not a conflict.
    let same = TextSource::new(
        "same.json",
        r#"{"tenant.member.user.created":{"handler":"MembershipChanged","action":"JOIN"}}"#,
    );
    let table = EventMap::load(&[&base as &dyn event_router::MapSource, &same]).expect("a table");
    assert_eq!(table.len(), 1);

    // And re-pointing is explicit.
    let mut table = EventMap::load(&[&base]).expect("a table");
    let replaced = table.replace("tenant.member.user.created", Route::new("OtherHandler"));
    assert_eq!(
        replaced.map(|route| route.handler),
        Some("MembershipChanged".to_owned())
    );
    assert_eq!(
        table
            .route("tenant.member.user.created", None)
            .expect("a route")
            .handler,
        "OtherHandler"
    );
}

#[test]
fn the_vector_file_covers_every_case_the_harness_runs() {
    let vectors = vectors();
    assert_eq!(vectors.len(), 19, "the harness's case count moved");
    for required in [
        "created_carries_action_and_fields",
        "unknown_type_left_alone",
        "a_file_adds_routes_without_restating_the_defaults",
        "a_route_without_a_handler_is_refused",
        "a_field_can_be_renamed",
    ] {
        assert!(vectors.contains_key(required), "{required} is missing");
    }
}
