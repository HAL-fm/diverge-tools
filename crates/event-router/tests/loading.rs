//! Loading a mapping table: two document shapes, duplicates, conflicts, and the round trip.

use event_router::{EventMap, FieldRule, LoadError, MapSource, Route, SourceError, TextSource};

fn object_document() -> &'static str {
    r#"{
      "tenant.example.thing.created": {
        "handler": "StorageEvent",
        "action": "CREATE",
        "fields": {"objectId": "object_id"}
      }
    }"#
}

fn array_document() -> &'static str {
    r#"{
      "routes": [
        {
          "type": "tenant.example.thing.created",
          "handler": "StorageEvent",
          "action": "CREATE",
          "fields": {
            "objectId": {"source": "object_id", "required": true},
            "note": "note"
          }
        }
      ]
    }"#
}

#[test]
fn both_document_shapes_load() {
    let object = EventMap::from_json("object.json", object_document()).expect("a table");
    let route = object.get("tenant.example.thing.created").expect("a route");
    assert_eq!(route.handler, "StorageEvent");
    assert_eq!(route.action.as_deref(), Some("CREATE"));
    assert_eq!(route.fields["objectId"], FieldRule::optional("object_id"));

    let array = EventMap::from_json("array.json", array_document()).expect("a table");
    let route = array.get("tenant.example.thing.created").expect("a route");
    assert_eq!(route.fields["objectId"], FieldRule::required("object_id"));
    assert!(!route.fields["note"].required);
}

#[test]
fn an_array_document_with_two_entries_for_one_type_is_refused() {
    // The object shape cannot express this — JSON objects have unique keys — so the array shape is where a
    // duplicate is detectable, and it is refused rather than last-wins.
    let document = r#"{
      "routes": [
        {"type": "tenant.example.a", "handler": "First"},
        {"type": "tenant.example.a", "handler": "Second"}
      ]
    }"#;
    let error = EventMap::from_json("dup.json", document).expect_err("a refusal");
    assert_eq!(error.code(), "duplicate_route");
    assert!(error.to_string().contains("tenant.example.a"));
}

#[test]
fn two_agreeing_sources_compose_and_two_disagreeing_ones_are_refused() {
    let base = TextSource::new("base.json", object_document());
    let same = TextSource::new("same.json", object_document());
    let different = TextSource::new(
        "different.json",
        r#"{"tenant.example.thing.created":{"handler":"OtherHandler"}}"#,
    );
    let extra = TextSource::new(
        "extra.json",
        r#"{"tenant.example.other":{"handler":"ChannelStateChanged"}}"#,
    );

    let table = EventMap::load(&[&base as &dyn MapSource, &same]).expect("a table");
    assert_eq!(table.len(), 1);

    let table = EventMap::load(&[&base as &dyn MapSource, &extra]).expect("a table");
    assert_eq!(table.len(), 2);

    match EventMap::load(&[&base as &dyn MapSource, &different]) {
        Err(error @ LoadError::ConflictingRoute { .. }) => {
            assert_eq!(error.code(), "conflicting_route");
            assert!(error.to_string().contains("StorageEvent"), "{error}");
            assert!(error.to_string().contains("OtherHandler"), "{error}");
        }
        other => panic!("expected a conflict, got {other:?}"),
    }
}

#[test]
fn an_absent_source_contributes_nothing_and_is_not_an_error() {
    let base = TextSource::new("base.json", object_document());
    let absent = TextSource::absent("absent.json");
    let table = EventMap::load(&[&base as &dyn MapSource, &absent]).expect("a table");
    assert_eq!(table.len(), 1);
    assert!(EventMap::load(&[]).expect("a table").is_empty());
}

#[test]
fn a_source_that_cannot_be_read_is_an_error_naming_the_source() {
    struct Broken;
    impl MapSource for Broken {
        fn name(&self) -> &str {
            "broken.json"
        }
        fn read(&self) -> Result<Option<String>, SourceError> {
            Err(SourceError::new("permission denied"))
        }
    }
    match EventMap::load(&[&Broken]) {
        Err(error @ LoadError::Source { .. }) => {
            assert_eq!(error.code(), "source_unreadable");
            assert!(error.to_string().contains("broken.json"), "{error}");
            assert!(error.to_string().contains("permission denied"), "{error}");
        }
        other => panic!("expected a source error, got {other:?}"),
    }
}

#[test]
fn every_malformed_document_is_refused_with_its_own_code() {
    let cases: &[(&str, &str)] = &[
        ("{", "unparseable_mapping"),
        ("[]", "mapping_shape"),
        (r#"{"tenant.x":"not an object"}"#, "mapping_shape"),
        (r#"{"tenant.x":{"handler":7}}"#, "mapping_shape"),
        (
            r#"{"tenant.x":{"handler":"H","action":7}}"#,
            "mapping_shape",
        ),
        (
            r#"{"tenant.x":{"handler":"H","fields":[]}}"#,
            "mapping_shape",
        ),
        (
            r#"{"tenant.x":{"handler":"H","fields":{"a":7}}}"#,
            "mapping_shape",
        ),
        (
            r#"{"tenant.x":{"handler":"H","fields":{"":{"source":"s"}}}}"#,
            "empty_name",
        ),
        (r#"{"":{"handler":"H"}}"#, "empty_name"),
        (r#"{" tenant.x":{"handler":"H"}}"#, "empty_name"),
        (r#"{"tenant.x":{"handler":"  "}}"#, "no_handler"),
        (r#"{"routes":[{"handler":"H"}]}"#, "mapping_shape"),
        (r#"{"routes":"not an array"}"#, "mapping_shape"),
    ];
    for (document, expected) in cases {
        match EventMap::from_json("map.json", document) {
            Err(error) => assert_eq!(error.code(), *expected, "{document}"),
            Ok(table) => panic!("{document} was accepted as {} routes", table.len()),
        }
    }
}

#[test]
fn a_required_flag_must_be_a_boolean() {
    let document = r#"{"tenant.x":{"handler":"H","fields":{"a":{"source":"s","required":"yes"}}}}"#;
    let error = EventMap::from_json("map.json", document).expect_err("a refusal");
    assert_eq!(error.code(), "mapping_shape");
}

#[test]
fn a_field_rule_needs_a_source() {
    for document in [
        r#"{"tenant.x":{"handler":"H","fields":{"a":{"required":true}}}}"#,
        r#"{"tenant.x":{"handler":"H","fields":{"a":{"source":""}}}}"#,
        r#"{"tenant.x":{"handler":"H","fields":{"a":{"source":"  "}}}}"#,
    ] {
        let error = EventMap::from_json("map.json", document).expect_err("a refusal");
        assert!(
            matches!(error.code(), "mapping_shape" | "empty_name"),
            "{document}: {}",
            error.code()
        );
    }
}

#[test]
fn an_empty_handler_is_refused_at_load() {
    // `{"handler": ""}` reads differently from an absent handler and is the same defect: a route that names
    // no handler routes nowhere.
    for document in [
        r#"{"tenant.x":{"handler":""}}"#,
        r#"{"tenant.x":{"handler":"   "}}"#,
        r#"{"tenant.x":{}}"#,
    ] {
        let error = EventMap::from_json("map.json", document).expect_err("a refusal");
        assert_eq!(error.code(), "no_handler", "{document}");
    }
}

#[test]
fn an_empty_action_is_absent() {
    let table = EventMap::from_json("map.json", r#"{"tenant.x":{"handler":"H","action":""}}"#)
        .expect("a table");
    assert_eq!(table.get("tenant.x").expect("a route").action, None);
}

#[test]
fn a_table_round_trips_through_its_own_json() {
    // The round trip is the check that the writer and the reader agree about every field the crate models —
    // including which fields are required, which the object shape cannot express and the array shape can.
    let mut table = EventMap::from_json("array.json", array_document()).expect("a table");
    table.replace(
        "tenant.example.bare",
        Route::new("TenantLifecycleEvent").with_action("UPDATED"),
    );

    let text = table.to_json().expect("canonical json");
    let reparsed = EventMap::from_json("round-trip.json", &text).expect("a table");
    assert_eq!(reparsed, table);

    // And the canonical form is stable: writing it twice gives the same bytes.
    assert_eq!(text, reparsed.to_json().expect("canonical json"));
    // The required flag survived, which the object shape would have lost.
    assert!(
        reparsed
            .get("tenant.example.thing.created")
            .expect("a route")
            .fields["objectId"]
            .required
    );
}

#[test]
fn a_table_with_no_fields_round_trips_without_a_fields_key() {
    let mut table = EventMap::new();
    table.replace("tenant.example.bare", Route::new("TenantLifecycleEvent"));
    let text = table.to_json().expect("canonical json");
    assert!(!text.contains("fields"), "{text}");
    assert_eq!(
        EventMap::from_json("round-trip.json", &text).expect("a table"),
        table
    );
}

#[test]
fn replace_reports_what_it_replaced() {
    let mut table = EventMap::from_json("object.json", object_document()).expect("a table");
    let replaced = table.replace("tenant.example.thing.created", Route::new("OtherHandler"));
    assert_eq!(
        replaced.map(|route| route.handler),
        Some("StorageEvent".to_owned())
    );
    assert_eq!(
        table
            .get("tenant.example.thing.created")
            .expect("a route")
            .handler,
        "OtherHandler"
    );
    // A brand-new type replaces nothing.
    assert!(
        table
            .replace("tenant.example.new", Route::new("H"))
            .is_none()
    );
}
