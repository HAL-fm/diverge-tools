//! The policy-resolution checks, ported with neutral ids.
//!
//! The source's checks asserted the same outcomes over its shipped fixtures: every policy resolves
//! by the id it declares, every filename agrees with that id, a policy's own fields survive the
//! load, an unknown id is a loud fallback, strict mode refuses it, and a duplicate declaration is a
//! hard error. The fixture names and the fields asserted here are neutral replacements; what each
//! check covers is named on the test.
//!
//! Check 1 - the index contains all shipped tenants.

mod support;

use policy_index_resolve::{Finding, PolicyIndex, Value, build};
use support::{field, shipped, text};

fn index() -> PolicyIndex {
    build(&shipped(), "gamma").expect("three policies with distinct ids")
}

#[test]
fn index_contains_every_shipped_policy() {
    // ported: policy resolution check 1 - the index contains all shipped tenants
    let index = index();
    assert_eq!(index.ids(), ["alpha", "beta", "gamma"]);
    assert_eq!(index.len(), 3);
    assert!(index.findings().is_empty(), "every filename matches its id");
}

#[test]
fn alpha_resolves_by_its_declared_id() {
    // ported: policy resolution check 2 - a shipped tenant resolves
    let resolution = index().resolve("alpha").expect("alpha is declared");
    assert!(resolution.resolved());
    assert_eq!(resolution.source(), "alpha.yaml");
    assert_eq!(resolution.requested(), "alpha");
    assert_eq!(resolution.id(), "alpha");
}

#[test]
fn alpha_filename_matches_its_declared_id() {
    // ported: policy resolution check 3 - a shipped tenant's filename matches its tenant_id
    let index = index();
    let entry = index.get("alpha").expect("alpha is declared");
    assert_eq!(entry.source(), "alpha.yaml");
    assert!(!index.findings().iter().any(|finding| matches!(
        finding,
        Finding::FilenameMismatch { source, .. } if source == "alpha.yaml"
    )));
}

#[test]
fn beta_resolves_by_its_declared_id() {
    // ported: policy resolution check 4 - a shipped tenant resolves
    let resolution = index().resolve("beta").expect("beta is declared");
    assert!(resolution.resolved());
    assert_eq!(resolution.source(), "beta.yaml");
    assert_eq!(resolution.requested(), "beta");
    assert_eq!(resolution.id(), "beta");
}

#[test]
fn beta_filename_matches_its_declared_id() {
    // ported: policy resolution check 5 - a shipped tenant's filename matches its tenant_id
    let index = index();
    let entry = index.get("beta").expect("beta is declared");
    assert_eq!(entry.source(), "beta.yaml");
    assert!(!index.findings().iter().any(|finding| matches!(
        finding,
        Finding::FilenameMismatch { source, .. } if source == "beta.yaml"
    )));
}

#[test]
fn gamma_resolves_by_its_declared_id() {
    // ported: policy resolution check 6 - a shipped tenant resolves
    let resolution = index().resolve("gamma").expect("gamma is declared");
    assert!(resolution.resolved());
    assert_eq!(resolution.source(), "gamma.yaml");
    assert_eq!(resolution.requested(), "gamma");
    assert_eq!(resolution.id(), "gamma");
}

#[test]
fn gamma_filename_matches_its_declared_id() {
    // ported: policy resolution check 7 - a shipped tenant's filename matches its tenant_id
    let index = index();
    let entry = index.get("gamma").expect("gamma is declared");
    assert_eq!(entry.source(), "gamma.yaml");
    assert!(!index.findings().iter().any(|finding| matches!(
        finding,
        Finding::FilenameMismatch { source, .. } if source == "gamma.yaml"
    )));
}

#[test]
fn loaded_policy_keeps_its_own_fields() {
    // ported: policy resolution check 8 - the loaded policy's own flags are the fixture's
    let resolution = index().load("beta", false).expect("beta is declared");
    assert_eq!(
        field(resolution.document(), &["auto_remediation", "enabled"]),
        Some(&Value::boolean(true))
    );
}

#[test]
fn loaded_policy_keeps_its_own_routing() {
    // ported: policy resolution check 9 - the loaded policy routes to its own sink
    let resolution = index().load("alpha", false).expect("alpha is declared");
    assert_eq!(
        field(resolution.document(), &["routing", "default_sink"]).and_then(Value::as_text),
        Some("sink-a")
    );
}

#[test]
fn each_policy_is_distinct_from_the_fallback() {
    // ported: policy resolution check 10 - a shipped policy is distinct from the fallback
    let index = index();
    let alpha = index.load("alpha", false).expect("alpha is declared");
    let fallback = index.load("nobody", false).expect("gamma is the fallback");
    assert_eq!(
        field(alpha.document(), &["organization"]).and_then(Value::as_text),
        Some("alpha-org")
    );
    assert_eq!(field(fallback.document(), &["organization"]), None);
    assert_ne!(alpha.document(), fallback.document());
}

#[test]
fn each_policy_routes_to_its_own_sink() {
    // ported: policy resolution check 11 - two policies do not share a destination
    let index = index();
    let alpha = index.load("alpha", false).expect("alpha is declared");
    let fallback = index.load("nobody", false).expect("gamma is the fallback");
    let alpha_sink = field(alpha.document(), &["routing", "default_sink"]).and_then(Value::as_text);
    let fallback_sink =
        field(fallback.document(), &["routing", "default_sink"]).and_then(Value::as_text);
    assert_eq!(alpha_sink, Some("sink-a"));
    assert_eq!(fallback_sink, Some("sink-g"));
    assert_ne!(alpha_sink, fallback_sink);
}

#[test]
fn unknown_id_reports_resolved_false() {
    // ported: policy resolution check 12 - an unknown tenant reports resolved=False
    let resolution = index()
        .resolve("does-not-exist")
        .expect("the fallback is present");
    assert!(!resolution.resolved());
}

#[test]
fn unknown_id_resolves_to_the_fallback_source() {
    // ported: policy resolution check 13 - an unknown tenant falls back to the fallback policy
    let resolution = index()
        .resolve("does-not-exist")
        .expect("the fallback is present");
    assert_eq!(resolution.source(), "gamma.yaml");
    assert_eq!(resolution.id(), "gamma");
    assert_eq!(resolution.requested(), "does-not-exist");
}

#[test]
fn strict_mode_refuses_the_fallback() {
    // ported: policy resolution check 14 - strict=True raises instead of falling back
    let refusal = index()
        .load("does-not-exist", true)
        .expect_err("strict mode refuses the fallback");
    assert_eq!(refusal.code(), "strict_fallback");
}

#[test]
fn duplicate_declared_id_refuses_the_index() {
    // ported: policy resolution check 15 - a duplicate tenant_id is a hard error
    let documents = vec![
        support::doc("alpha.yaml", vec![("tenant_id", text("x"))]),
        support::doc("beta.yaml", vec![("tenant_id", text("x"))]),
    ];
    let refusal = build(&documents, "gamma").expect_err("an ambiguous index is refused");
    assert_eq!(refusal.code(), "duplicate_id");
    match refusal {
        policy_index_resolve::Refusal::DuplicateId { id, first, second } => {
            assert_eq!(id, "x");
            assert_eq!(first, "alpha.yaml");
            assert_eq!(second, "beta.yaml");
        }
        other => panic!("expected duplicate_id, got {other}"),
    }
}
