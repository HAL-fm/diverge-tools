//! The config subject: identity, platform, the two payloads, and the authority block.
//!
//! Ported from the reference's subject tests, cited per test, plus the vectors measured against the
//! reference with neutral profile values and the reference's structure.

mod support;

use receipt_projection::{Code, Profile, SubjectSpec, Value};

/// ported: `test_config_subject_validates`
///
/// Covers `receipts.py` lines 86-112: the identifier, the platform chosen by kind, both payloads
/// with the dialect reference, and the authority block. The expected bytes are the reference's
/// document with the neutral profile's names.
#[test]
fn config_subject_validates_and_renders_the_reference_document() {
    let subject = support::projector()
        .config_subject(
            &SubjectSpec::new(
                "device",
                "host-01",
                Value::object([("labels", Value::from(vec![Value::from("managed")]))]),
            )
            .observed(support::one("status", Value::from("online")), support::AT),
        )
        .expect("a subject the contract admits");

    assert_eq!(
        subject.to_json(),
        concat!(
            r#"{"authority":{"grant":"diverge:grant:tenants/a","holder":"diverge:realm:realm-a","#,
            r#""revocable":true,"scope":["observe","plan","apply"]},"#,
            r#""desired":{"payload":{"labels":["managed"]},"#,
            r#""schemaRef":"https://contracts.diverge.invalid/dialects/fleet.v1.json"},"#,
            r#""id":"urn:diverge:fleet:device:host-01","kind":"device","#,
            r#""observed":{"observedAt":"2026-01-02T03:04:05.678Z","payload":{"status":"online"},"#,
            r#""schemaRef":"https://contracts.diverge.invalid/dialects/fleet.v1.json","#,
            r#""sourceRef":"diverge://fleet/fleet-a"},"#,
            r#""platform":"diverge.inventory"}"#
        )
    );
}

/// ported: `test_authority_block_from_realm_and_mount`
///
/// Covers `receipts.py` lines 77-84: the holder as supplied, the grant from the mount, the default
/// scope, and `revocable`.
#[test]
fn authority_block_from_the_realm_and_the_mount() {
    let authority = support::projector().authority(Some("holder-a"), None);

    assert_eq!(authority.holder, "holder-a");
    assert_eq!(authority.grant, "diverge:grant:tenants/a");
    assert_eq!(authority.scope, ["observe", "plan", "apply"]);
    assert!(authority.revocable);
}

/// The empty holder's default is the realm (`receipts.py` line 80, `holder or f"realm:..."`).
#[test]
fn an_empty_holder_defaults_to_the_realm() {
    let projector = support::projector();

    assert_eq!(
        projector.authority(None, None).holder,
        "diverge:realm:realm-a"
    );
    assert_eq!(
        projector.authority(Some(""), None).holder,
        "diverge:realm:realm-a"
    );
    assert_eq!(
        projector.authority(Some("holder-a"), None).holder,
        "holder-a"
    );
}

/// ported: `test_config_subject_validates` (the identity and platform
/// assertions)
///
/// Covers `receipts.py` lines 73-75 and 96: the identifier is `<root>:<scope>:<kind>:<name>`, and
/// the platform is the one mapped to the kind -- `device` to the inventory platform, anything else
/// to the mesh platform.
#[test]
fn the_identifier_is_root_scope_kind_name_and_the_platform_follows_the_kind() {
    let projector = support::projector();

    assert_eq!(
        projector.subject_id("device", "host-01").expect("a name"),
        "urn:diverge:fleet:device:host-01"
    );
    assert_eq!(
        projector.subject_id("mesh-node", "mesh-a").expect("a name"),
        "urn:diverge:fleet:mesh-node:mesh-a"
    );

    let device = projector
        .config_subject(&SubjectSpec::new("device", "host-01", support::empty()))
        .expect("a subject");
    let mesh = projector
        .config_subject(&SubjectSpec::new("mesh-node", "mesh-a", support::empty()))
        .expect("a subject");

    assert_eq!(device.platform, "diverge.inventory");
    assert_eq!(mesh.platform, "diverge.mesh");
}

/// Covers `receipts.py` lines 104-110: `observed` is present only when an observation is supplied,
/// and an empty payload is still an observation.
#[test]
fn observed_is_present_only_when_an_observation_is_supplied() {
    let projector = support::projector();

    let unobserved = projector
        .config_subject(&SubjectSpec::new("device", "host-01", support::empty()))
        .expect("a subject");
    assert!(unobserved.observed.is_none());
    assert!(!unobserved.to_json().contains("observed"));
    assert!(!unobserved.to_json().contains("receipts"));

    let observed = projector
        .config_subject(
            &SubjectSpec::new("device", "host-01", support::empty())
                .observed(support::empty(), support::AT),
        )
        .expect("a subject");
    assert!(observed.observed.is_some());
    assert_eq!(
        observed.to_json(),
        concat!(
            r#"{"authority":{"grant":"diverge:grant:tenants/a","#,
            r#""holder":"diverge:realm:realm-a","revocable":true,"#,
            r#""scope":["observe","plan","apply"]},"#,
            r#""desired":{"payload":{},"#,
            r#""schemaRef":"https://contracts.diverge.invalid/dialects/fleet.v1.json"},"#,
            r#""id":"urn:diverge:fleet:device:host-01","kind":"device","#,
            r#""observed":{"observedAt":"2026-01-02T03:04:05.678Z","payload":{},"#,
            r#""schemaRef":"https://contracts.diverge.invalid/dialects/fleet.v1.json","#,
            r#""sourceRef":"diverge://fleet/fleet-a"},"platform":"diverge.inventory"}"#
        )
    );
}

/// A payload that is not an object is refused where the reference's validator refuses it: at
/// `desired.payload` (`receipts.py` lines 98-103, measured: `[1, 2] is not of type 'object'`).
#[test]
fn a_desired_payload_that_is_not_an_object_is_refused() {
    let refusal = support::projector()
        .config_subject(&SubjectSpec::new(
            "device",
            "host-01",
            Value::from(vec![Value::from(1_i64), Value::from(2_i64)]),
        ))
        .expect_err("a list is not a payload");

    assert_eq!(refusal.code(), Code::ContractViolation);
    let paths: Vec<String> = refusal
        .violations()
        .iter()
        .map(|violation| violation.path().to_string())
        .collect();
    assert_eq!(paths, ["desired.payload"]);
}

/// The same rule for the observed payload (`receipts.py` lines 105-108), and the field the
/// reference refuses is the one named here too.
#[test]
fn an_observed_payload_that_is_not_an_object_is_refused() {
    let refusal = support::projector()
        .config_subject(
            &SubjectSpec::new("device", "host-01", support::empty())
                .observed(Value::from("online"), support::AT),
        )
        .expect_err("a string is not a payload");

    assert_eq!(refusal.code(), Code::ContractViolation);
    let paths: Vec<String> = refusal
        .violations()
        .iter()
        .map(|violation| violation.path().to_string())
        .collect();
    assert_eq!(paths, ["observed.payload"]);
}

/// An observation with no instant is refused: the reference stamps `observedAt` from its clock
/// (`receipts.py` line 108), and the clock is the caller's here (gotcha 4).
#[test]
fn an_observation_with_no_instant_is_refused() {
    let refusal = support::projector()
        .config_subject(
            &SubjectSpec::new("device", "host-01", support::empty()).observed(support::empty(), ""),
        )
        .expect_err("no instant");

    assert_eq!(refusal.code(), Code::ContractViolation);
    let paths: Vec<String> = refusal
        .violations()
        .iter()
        .map(|violation| violation.path().to_string())
        .collect();
    assert_eq!(paths, ["observed.observedAt"]);
}

/// A name that is not in the identifier's name class cannot be escaped into it, and is refused
/// before it is used (gotcha 2).
#[test]
fn a_name_outside_the_name_class_is_refused() {
    let projector = support::projector();

    for name in ["host 01", "host~01", "host:01", "hote\u{0301}"] {
        let refusal = projector
            .subject_id("device", name)
            .expect_err("a name the class does not admit");
        assert_eq!(refusal.code(), Code::NameNotRepresentable, "{name:?}");
    }

    let refusal = projector
        .subject_id("Device", "host-01")
        .expect_err("a kind with a capital letter");
    assert_eq!(refusal.code(), Code::KindNotRepresentable);
}

/// Every name a record carries comes from the profile, so a deployment with its own names renders
/// its own documents (gotcha 9).
#[test]
fn another_deployments_names_render_in_the_record() {
    let profile = Profile {
        id_root: "urn:example".to_owned(),
        id_scope: "plant-7".to_owned(),
        platform_by_kind: vec![("device".to_owned(), "example.inventory".to_owned())],
        platform_other: "example.mesh".to_owned(),
        dialect_ref: "https://contracts.example.invalid/plant.json".to_owned(),
        holder_prefix: "example:realm".to_owned(),
        grant_prefix: "example:grant".to_owned(),
        source_scheme: "example".to_owned(),
        source_authority: "site".to_owned(),
        ..Profile::neutral()
    };
    let projector = receipt_projection::Projector::new(
        profile,
        receipt_projection::Deployment::new("realm-b", "tenants/b", "site-b"),
    )
    .expect("a named deployment");

    let subject = projector
        .config_subject(
            &SubjectSpec::new("device", "host-02", support::empty())
                .observed(support::empty(), support::AT),
        )
        .expect("a subject");

    assert_eq!(subject.id, "urn:example:plant-7:device:host-02");
    assert_eq!(subject.platform, "example.inventory");
    assert_eq!(subject.authority.holder, "example:realm:realm-b");
    assert_eq!(subject.authority.grant, "example:grant:tenants/b");
    assert_eq!(
        subject.desired.schema_ref,
        "https://contracts.example.invalid/plant.json"
    );
    assert_eq!(
        subject
            .observed
            .as_ref()
            .expect("an observation")
            .source_ref,
        "example://site/site-b"
    );
}
