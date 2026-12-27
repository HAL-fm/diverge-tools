//! One test per gotcha, written as the behaviour the fix promises, plus purity and determinism.
//!
//! The gotchas this file covers are 2, 5, 6, 7 and 8; gotcha 1 is the RED case in
//! `tests/append_only.rs`, and 3, 4 and 9 are the seams, whose evidence is that the crate has no
//! dependency, takes no clock, and carries its names as data.

mod support;

use receipt_projection::{Code, Deployment, Map, Profile, Projector, SubjectSpec, Value};

// --- gotcha 2: pointer escaping defeated the identifier pattern -------------------------------

/// A name containing a slash is kept verbatim.
///
/// The reference escapes `/` to `~1` (`receipts.py` line 60) and its own identifier pattern then
/// rejects the result (measured: `...:dir~1a` does not match the pattern). The name class admits a
/// slash, so no escape is needed and none is made.
#[test]
fn a_slash_in_a_name_is_kept_verbatim() {
    let projector = support::projector();

    assert_eq!(
        projector.subject_id("device", "dir/a").expect("a name"),
        "urn:diverge:fleet:device:dir/a"
    );

    let subject = projector
        .config_subject(&SubjectSpec::new("device", "dir/a", support::empty()))
        .expect("a subject");
    assert_eq!(subject.id, "urn:diverge:fleet:device:dir/a");
    subject.check(projector.profile()).expect("valid");
}

/// A name containing a tilde is refused with a reason rather than escaped into an identifier the
/// contract rejects.
///
/// The reference escapes `~` to `~0` (measured: `host~01` becomes `host~001`) and the pattern
/// rejects it. No escape within the name class can spell a tilde, so the name is refused before it
/// is used, and the refusal says why.
#[test]
fn a_tilde_in_a_name_is_refused_with_the_reason() {
    let refusal = support::projector()
        .subject_id("device", "host~01")
        .expect_err("a tilde cannot be spelled in the name class");

    assert_eq!(refusal.code(), Code::NameNotRepresentable);
    assert!(refusal.detail().contains('~'), "{}", refusal.detail());
    assert!(
        refusal.detail().contains("[A-Za-z0-9._/-]"),
        "the class is named: {}",
        refusal.detail()
    );
}

/// A name containing a space is refused here as it is refused by the reference's pattern, but with
/// a refusal that names the name and the class instead of a regular expression.
#[test]
fn a_space_in_a_name_is_refused() {
    let refusal = support::projector()
        .subject_id("device", "host 01")
        .expect_err("a space is not in the name class");

    assert_eq!(refusal.code(), Code::NameNotRepresentable);
    assert!(refusal.detail().contains("' '"), "{}", refusal.detail());
}

// --- gotcha 5: an empty scope widened to the default -----------------------------------------

/// An explicit empty scope permits nothing, and it stays empty.
///
/// The reference's `scope or [...]` (`receipts.py` line 82) turns an explicit empty list into all
/// three operations (measured).
#[test]
fn an_explicit_empty_scope_stays_empty() {
    let authority = support::projector().authority(Some("holder-a"), Some(Vec::new()));

    assert!(authority.scope.is_empty());
    assert!(
        authority.to_value().to_json().contains("\"scope\":[]"),
        "{}",
        authority.to_value().to_json()
    );
}

/// An absent scope takes the profile's default, which is the reference's three operations for the
/// neutral profile and whatever the deployment declares otherwise.
#[test]
fn an_absent_scope_takes_the_profile_default() {
    let projector = support::projector();
    assert_eq!(
        projector.authority(None, None).scope,
        ["observe", "plan", "apply"]
    );

    let narrow = Projector::new(
        Profile {
            default_scope: vec!["observe".to_owned()],
            ..Profile::neutral()
        },
        Deployment::new("realm-a", "tenants/a", "fleet-a"),
    )
    .expect("a named deployment");
    assert_eq!(narrow.authority(None, None).scope, ["observe"]);
}

/// A scope supplied with operations keeps exactly those, in the order supplied.
#[test]
fn a_supplied_scope_is_kept_in_order() {
    let authority = support::projector().authority(
        Some("holder-a"),
        Some(vec!["apply".to_owned(), "plan".to_owned()]),
    );

    assert_eq!(authority.scope, ["apply", "plan"]);
}

// --- gotcha 6: inputs were aliased -----------------------------------------------------------

/// A payload is copied into the subject, so editing the caller's object afterwards does not change
/// a record that was already checked.
///
/// The reference returns the same dictionary it was handed (measured: `desired.payload is` the
/// caller's object, and mutating it changes the record).
#[test]
fn a_payload_is_copied_not_aliased() {
    let projector = support::projector();
    let mut payload = Map::new();
    payload.insert("status".to_owned(), Value::from("online"));

    let subject = projector
        .config_subject(&SubjectSpec::new(
            "device",
            "host-01",
            Value::Object(payload.clone()),
        ))
        .expect("a subject");
    payload.insert("status".to_owned(), Value::from("offline"));
    payload.insert("injected".to_owned(), Value::from(true));

    assert_eq!(
        subject.desired.payload.to_json(),
        r#"{"status":"online"}"#,
        "the record kept its own copy"
    );

    let second = projector
        .config_subject(&SubjectSpec::new(
            "device",
            "host-01",
            Value::Object(payload),
        ))
        .expect("a subject");
    assert_ne!(subject, second, "two builds are two values");
}

/// An observed payload is copied the same way.
#[test]
fn an_observed_payload_is_copied_not_aliased() {
    let projector = support::projector();
    let mut observed = Map::new();
    observed.insert("status".to_owned(), Value::from("online"));

    let subject = projector
        .config_subject(
            &SubjectSpec::new("device", "host-01", support::empty())
                .observed(Value::Object(observed.clone()), support::AT),
        )
        .expect("a subject");
    observed.insert("status".to_owned(), Value::from("offline"));

    assert_eq!(
        subject
            .observed
            .as_ref()
            .expect("an observation")
            .payload
            .to_json(),
        r#"{"status":"online"}"#
    );
}

// --- gotcha 7: formats were not asserted ------------------------------------------------------

/// Every instant a record carries is checked for shape: the receipt's `at`, the subject's
/// `observedAt` and the activity's `published`.
///
/// The reference's validator has no `date-time` assertion at all: it passes no format checker
/// (`receipts.py` line 69, `activities.py` line 82), and with one, the assertion still needs an
/// optional package that is not installed here, so `yesterday` is accepted either way (measured).
#[test]
fn every_instant_is_checked_for_shape() {
    let projector = support::projector();

    let receipt = projector
        .receipt(
            &support::applied(),
            "yesterday",
            "reconciler-a",
            "https://bus.invalid/a/1",
        )
        .expect_err("not an instant");
    assert_eq!(receipt.code(), Code::ContractViolation);

    let subject = projector
        .config_subject(
            &SubjectSpec::new("device", "host-01", support::empty())
                .observed(support::empty(), "yesterday"),
        )
        .expect_err("not an instant");
    assert_eq!(subject.code(), Code::ContractViolation);

    let activity = projector
        .offer(&support::spec("1", "yesterday"), support::empty())
        .expect_err("not an instant");
    assert_eq!(activity.code(), Code::ContractViolation);

    // The shapes that are instants pass, including a fraction and an offset.
    for instant in [
        "2026-01-02T03:04:05Z",
        "2026-01-02T03:04:05.678Z",
        "2026-01-02T03:04:05+02:00",
        "2026-01-02t03:04:05z",
    ] {
        assert!(
            receipt_projection::time::reads_as_instant(instant),
            "{instant}"
        );
    }
    for instant in [
        "yesterday",
        "2026-01-02",
        "2026-01-02T03:04:05",
        "2026-13-02T03:04:05Z",
        "2026-01-02T24:04:05Z",
        "",
    ] {
        assert!(
            !receipt_projection::time::reads_as_instant(instant),
            "{instant}"
        );
    }
}

/// Every IRI-shaped field is checked for an absolute URI, none of which the reference asserts.
#[test]
fn every_reference_is_checked_for_an_absolute_uri() {
    assert!(receipt_projection::uri::is_absolute(
        "urn:diverge:fleet:device:host-01"
    ));
    assert!(receipt_projection::uri::is_absolute(
        "https://bus.invalid/a/1"
    ));
    assert!(!receipt_projection::uri::is_absolute("not a uri"));
    assert!(!receipt_projection::uri::is_absolute("/a/1"));
    assert!(!receipt_projection::uri::is_absolute("https://"));
    assert!(!receipt_projection::uri::is_absolute("1urn:x"));
    assert!(!receipt_projection::uri::is_absolute(""));

    // A dialect reference nothing can resolve is carried, not fetched (gotcha 3).
    let projector = Projector::new(
        Profile {
            dialect_ref: "urn:example:dialect".to_owned(),
            ..Profile::neutral()
        },
        Deployment::new("realm-a", "tenants/a", "fleet-a"),
    )
    .expect("a named deployment");
    let subject = projector
        .config_subject(&SubjectSpec::new("device", "host-01", support::empty()))
        .expect("a subject");
    assert_eq!(subject.desired.schema_ref, "urn:example:dialect");
}

// --- gotcha 8: a success could carry an error, and the summary printed None -------------------

/// A successful dry run that carries an error is still `planned`, and the summary says what failed
/// without inventing a phase.
///
/// The reference prints `error_phase=None error=odd` (measured).
#[test]
fn a_success_carrying_an_error_keeps_its_action_and_prints_no_none() {
    let outcome = support::planned().with_failure(receipt_projection::Failure::new("odd"));
    let summary = outcome.summary();

    assert_eq!(
        outcome.action(),
        receipt_projection::Action::Planned,
        "a success is a plan when it is a dry run"
    );
    assert!(summary.ends_with(" error=odd"), "{summary}");
    assert!(!summary.contains("None"), "{summary}");
}

// --- the seams: no clock, no identifier, no schema document, names as data ---------------------

/// Every name is data: the profile is checked at construction, so a name that could not produce a
/// valid record is refused before anything is built.
#[test]
fn the_profile_is_checked_before_anything_is_built() {
    let empty_root = Projector::new(
        Profile {
            id_root: String::new(),
            ..Profile::neutral()
        },
        Deployment::new("realm-a", "tenants/a", "fleet-a"),
    )
    .expect_err("an empty root");
    assert_eq!(empty_root.code(), Code::NamingIncomplete);

    let bad_reference = Projector::new(
        Profile {
            actor_base: "not a uri".to_owned(),
            ..Profile::neutral()
        },
        Deployment::new("realm-a", "tenants/a", "fleet-a"),
    )
    .expect_err("an actor base that is not a URI");
    assert_eq!(bad_reference.code(), Code::NamingNotShaped);

    let no_realm = Projector::new(
        Profile::neutral(),
        Deployment::new("", "tenants/a", "fleet-a"),
    )
    .expect_err("no realm");
    assert_eq!(no_realm.code(), Code::NamingIncomplete);

    let neutral = Projector::new(
        Profile::neutral(),
        Deployment::new("realm-a", "tenants/a", "fleet-a"),
    );
    assert!(neutral.is_ok(), "the neutral defaults are valid");
}

/// Determinism: the same inputs give byte-identical records, and comparison is by fields rather
/// than by rendered text.
#[test]
fn the_same_inputs_give_the_same_bytes() {
    let projector = support::projector();
    let spec = SubjectSpec::new(
        "device",
        "host-01",
        Value::object([
            ("zulu", Value::from(1_i64)),
            ("alpha", Value::from("first")),
            (
                "nested",
                Value::object([("b", Value::from(true)), ("a", Value::Null)]),
            ),
        ]),
    )
    .observed(support::one("status", Value::from("online")), support::AT);

    let left = projector.config_subject(&spec).expect("a subject");
    let right = projector.config_subject(&spec).expect("a subject");
    assert_eq!(left.to_json(), right.to_json());
    assert_eq!(left, right);

    // Keys are sorted, so the order the caller wrote them in does not reach the bytes.
    assert!(
        left.to_json()
            .contains(r#""payload":{"alpha":"first","nested":{"a":null,"b":true},"zulu":1}"#),
        "{}",
        left.to_json()
    );

    let activity_left = projector
        .offer(
            &support::spec("1", support::AT),
            support::one("total_changes", Value::from(2_i64)),
        )
        .expect("an offer");
    let activity_right = projector
        .offer(
            &support::spec("1", support::AT),
            support::one("total_changes", Value::from(2_i64)),
        )
        .expect("an offer");
    assert_eq!(activity_left.to_json(), activity_right.to_json());

    // A difference in a field is a difference in the bytes, presence included.
    let later = projector
        .offer(&support::spec("1", support::LATER), support::empty())
        .expect("an offer");
    assert_ne!(activity_left.to_json(), later.to_json());
    assert_ne!(activity_left, later);
}

/// Purity: the specs a caller passes in are borrowed, and nothing about them changes.
#[test]
fn inputs_are_not_mutated() {
    let projector = support::projector();
    let spec = SubjectSpec::new(
        "device",
        "host-01",
        Value::object([("labels", Value::from(vec![Value::from("managed")]))]),
    )
    .observed(support::one("status", Value::from("online")), support::AT)
    .holder("holder-a")
    .scope(vec!["plan".to_owned()]);
    let before = spec.clone();

    let subject = projector.config_subject(&spec).expect("a subject");
    assert_eq!(spec, before, "the spec is unchanged");

    let activity_spec = support::spec("1", support::AT);
    let activity_before = activity_spec.clone();
    projector
        .offer(
            &activity_spec,
            support::one("total_changes", Value::from(2_i64)),
        )
        .expect("an offer");
    assert_eq!(activity_spec, activity_before, "the spec is unchanged");

    let receipt = support::receipt();
    let receipt_before = receipt.clone();
    projector.attach(&subject, &receipt).expect("an attach");
    assert_eq!(receipt, receipt_before, "the receipt is unchanged");
}
