//! The retention table: what loads, what is refused, and what a name has to be.
//!
//! ported: contracts/retention.registry.json (R1 one vocabulary one authority, R3 the instance carries the
//! window, R4 no silent retention, R7 registration precedes use)

mod support;

use canonical_json::Value;
use evidence_manifest::{Assignment, Error, Manifest, Retention, RetentionClass, RetentionTable};

use support::{contract, manifest, parts, table, vector};

#[test]
fn the_table_loads_from_its_registry_document() {
    let table = table();
    assert_eq!(table.registry(), "example.retention/v1");
    assert_eq!(table.version(), Some("1.0.0"));
    assert_eq!(
        table.marker().map(|marker| marker.name.as_str()),
        Some("review-required")
    );
    let mut names: Vec<&str> = table.classes().map(|class| class.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        vec![
            "for-checking",
            "for-its-origin",
            "until-superseded",
            "while-risky"
        ]
    );
}

// ported: contracts/retention.registry.json (R2: a class names a reason, and supplies its window)
#[test]
fn every_registered_class_resolves_to_its_own_default_window() {
    let table = table();
    for (name, window) in [
        ("for-checking", "indefinite"),
        ("for-its-origin", "custody"),
        ("while-risky", "shortest-viable"),
        ("until-superseded", "at-supersession"),
    ] {
        match table.resolve(name).expect("a registered class") {
            Assignment::Class(class) => {
                assert_eq!(class.default_window, window, "{name}");
                assert!(!class.means.is_empty(), "{name} carries its reason");
            }
            Assignment::Unclassed(_) => panic!("{name} must not resolve to the marker"),
        }
        let assigned = Retention::assign(&table, name).expect("an assignable class");
        assert_eq!(assigned.window(), Some(window), "{name}");
        assert!(assigned.is_classed());
    }
}

// ported: contracts/retention.registry.json ("review-required is not a class")
#[test]
fn the_marker_resolves_to_unclassed_and_never_to_a_class() {
    let table = table();
    assert!(matches!(
        table.resolve("review-required").expect("the marker"),
        Assignment::Unclassed(_)
    ));
    assert!(
        table.class("review-required").is_err(),
        "the marker is not a class, so the class lookup must not return it"
    );
}

// ported: contracts/retention.registry.json (R7: registration precedes use)
#[test]
fn an_unregistered_class_is_refused() {
    let table = table();
    let refusal = table.resolve("kept-forever").expect_err("a refusal");
    assert_eq!(refusal.code(), "unknown_retention");
    assert_eq!(
        retention_assign_code("kept-forever"),
        "unknown_retention",
        "assigning an unregistered name is the same refusal"
    );
}

/// Assign a name and report the code, so the assertion reads as one line.
fn retention_assign_code(name: &str) -> &'static str {
    Retention::assign(&table(), name)
        .expect_err("a refusal")
        .code()
}

// ported: contracts/retention.registry.json (a class the table does not register is not silently kept)
#[test]
fn a_manifest_whose_class_is_not_registered_is_refused() {
    let document = support::vector("manifest.json");
    let mut document = document;
    if let Value::Object(map) = &mut document {
        map.insert(
            "retention".to_owned(),
            Value::Text("kept-forever".to_owned()),
        );
        map.insert(
            "retention_window".to_owned(),
            Value::Text("forever".to_owned()),
        );
    }
    let record = Manifest::from_value(&document).expect("a structurally parseable manifest");
    let refusal = record.validate(&contract()).expect_err("a refusal");
    assert_eq!(refusal.code(), "unknown_retention");
}

// ported: contracts/retention.registry.json (R3: a classed artifact records the concrete window)
#[test]
fn a_classed_retention_with_no_window_is_refused() {
    let document = support::vector("manifest.json");
    let mut document = document;
    if let Value::Object(map) = &mut document {
        map.remove("retention_window");
    }
    let record = Manifest::from_value(&document).expect("a structurally parseable manifest");
    assert!(!record.retention.is_classed());
    let refusal = record.validate(&contract()).expect_err("a refusal");
    assert_eq!(refusal.code(), "missing_retention_window");
}

// ported: contracts/retention.registry.json (the marker "has no window because no decision has been made")
#[test]
fn the_marker_may_not_carry_a_window() {
    let document = support::vector("manifest.json");
    let mut document = document;
    if let Value::Object(map) = &mut document {
        map.insert(
            "retention".to_owned(),
            Value::Text("review-required".to_owned()),
        );
    }
    let record = Manifest::from_value(&document).expect("a structurally parseable manifest");
    let refusal = record.validate(&contract()).expect_err("a refusal");
    assert_eq!(refusal.code(), "unexpected_retention_window");
}

#[test]
fn a_window_that_is_only_whitespace_is_refused() {
    let table = table();
    assert_eq!(
        Retention::assign_with_window(&table, "for-checking", "   ")
            .expect_err("a refusal")
            .code(),
        "missing_retention_window"
    );
}

#[test]
fn a_window_cannot_be_assigned_to_the_marker() {
    let table = table();
    assert_eq!(
        Retention::assign_with_window(&table, "review-required", "forever")
            .expect_err("a refusal")
            .code(),
        "unknown_retention",
        "the marker is not a class, so it cannot be given a class's window"
    );
}

// ported: contracts/retention.registry.json (a registry with no vocabulary registers nothing)
#[test]
fn a_table_that_registers_nothing_is_refused() {
    let document = canonical_json::from_json(
        r#"{"registry": "example.retention/v1", "classes": [], "marker": {"name": "review-required"}}"#,
    )
    .expect("json");
    assert_eq!(
        RetentionTable::from_value(&document)
            .expect_err("a refusal")
            .code(),
        "schema_violation"
    );
}

#[test]
fn a_class_without_a_default_window_is_refused() {
    let document = canonical_json::from_json(
        r#"{"registry": "example.retention/v1", "classes": [{"class": "for-checking"}]}"#,
    )
    .expect("json");
    assert_eq!(
        RetentionTable::from_value(&document)
            .expect_err("a refusal")
            .code(),
        "schema_violation"
    );
}

#[test]
fn a_class_registered_twice_is_refused() {
    let document = canonical_json::from_json(
        r#"{"registry": "example.retention/v1", "classes": [
            {"class": "for-checking", "default_window": "indefinite"},
            {"class": "for-checking", "default_window": "thirty-days"}
        ]}"#,
    )
    .expect("json");
    assert_eq!(
        RetentionTable::from_value(&document)
            .expect_err("a refusal")
            .code(),
        "schema_violation",
        "a registry with two answers for one name has no authority"
    );
}

#[test]
fn a_table_with_no_registry_id_is_refused() {
    let document =
        canonical_json::from_json(r#"{"classes": [{"class": "c", "default_window": "w"}]}"#)
            .expect("json");
    assert_eq!(
        RetentionTable::from_value(&document)
            .expect_err("a refusal")
            .code(),
        "schema_violation"
    );
}

#[test]
fn a_table_that_is_not_an_object_is_refused() {
    let document = canonical_json::from_json("[]").expect("json");
    assert_eq!(
        RetentionTable::from_value(&document)
            .expect_err("a refusal")
            .code(),
        "schema_violation"
    );
}

#[test]
fn a_class_with_no_name_is_refused() {
    let document = canonical_json::from_json(
        r#"{"registry": "example.retention/v1", "classes": [{"default_window": "indefinite"}]}"#,
    )
    .expect("json");
    assert_eq!(
        RetentionTable::from_value(&document)
            .expect_err("a refusal")
            .code(),
        "schema_violation"
    );
}

// A registry is a living document with prose and decision records in it, so the loader reads what it needs and
// ignores the rest. That is deliberately the opposite of `Manifest::from_value`, which refuses an unknown key.
#[test]
fn a_registry_may_carry_keys_the_crate_does_not_act_on() {
    let document = vector("retention-table.json");
    let loaded = RetentionTable::from_value(&document).expect("a loadable table");
    assert_eq!(loaded.classes().count(), 4);
    assert_eq!(
        loaded
            .class("for-its-origin")
            .expect("a class")
            .default_window,
        "custody"
    );
}

#[test]
fn a_table_built_by_hand_behaves_like_a_loaded_one() {
    let built = RetentionTable::new("example.retention/v1")
        .with_class(
            RetentionClass::new("for-checking", "indefinite").with_means("kept to be checked"),
        )
        .with_marker(evidence_manifest::Marker::new("review-required"));
    let document = canonical_json::from_json(
        r#"{
            "registry": "example.retention/v1",
            "classes": [{"class": "for-checking", "means": "kept to be checked", "default_window": "indefinite"}],
            "marker": {"name": "review-required"}
        }"#,
    )
    .expect("json");
    let loaded = RetentionTable::from_value(&document).expect("a loadable table");
    assert_eq!(built, loaded);
    assert_eq!(
        Retention::assign(&built, "for-checking").expect("a class"),
        Retention::assign(&loaded, "for-checking").expect("a class"),
        "the same vocabulary assigns the same window however it was built"
    );
}

#[test]
fn an_empty_table_refuses_every_name() {
    let empty = RetentionTable::new("example.retention/v1");
    assert!(matches!(
        empty.resolve("for-checking"),
        Err(Error::UnknownRetention(_))
    ));
    assert!(
        empty.resolve("review-required").is_err(),
        "a table with no marker cannot classify by omission either"
    );
}

// ported: contracts/retention.registry.json (a class supplies a default; the instance records the result)
#[test]
fn the_default_window_is_applied_at_construction_and_recorded_even_when_it_equals_the_default() {
    let contract = contract();
    let mut parts = parts(&contract);
    let assigned = Retention::assign(&contract.retention, "for-its-origin").expect("a class");
    assert_eq!(assigned.window(), Some("custody"));
    parts.retention = assigned;
    let record = Manifest::new(&contract, parts).expect("a manifest");
    assert_eq!(record.retention.window(), Some("custody"));
    let Value::Object(map) = record.to_value() else {
        panic!("an object");
    };
    assert_eq!(
        map.get("retention_window"),
        Some(&Value::Text("custody".to_owned())),
        "the window is written on the instance, not inferred from the class"
    );
}

#[test]
fn the_marker_is_not_counted_as_a_class() {
    let table = table();
    assert!(
        !table.classes().any(|class| class.name == "review-required"),
        "the marker must not appear in the class list a report counts"
    );
    assert_eq!(table.classes().count(), 4);
}

#[test]
fn a_class_name_is_compared_exactly() {
    let table = table();
    assert!(
        table.resolve("For-Checking").is_err(),
        "a class name is a bare token from the registry, not a case-insensitive label"
    );
    assert_eq!(manifest().retention.name(), "for-checking");
}
