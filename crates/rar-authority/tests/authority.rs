//! Authority tests: the grant rules, the bundle, the ACL decision and the scaling rules.
//!
//! Fixtures are inert. The naming profile below declares one prefix per band, so a role can be
//! named either bare (`operator`) or as an identifier (`dive:operator:ops-1`) and both resolve to
//! the same catalog entry.

use naming_profile::Registry;
use rar_authority::{
    AclRequest, AuthorityBundle, CompileRequest, CustomRoleSpec, Field, Grantor, LevelThresholds,
    Mode, PlatformProfile, Resolution, RoleCatalog, RoleEntry, ScalingRule, ScopeBand, Standing,
    Vitality, Vocabulary, capabilities, check_grant, compile, evaluate_acl,
    sanitize_metadata_value, validate_metadata,
};
use std::collections::{BTreeMap, BTreeSet};

const PROFILE: &str = r#"{
  "prefixes": [
    {"prefix": "dive:member:", "class": "member", "pattern": "^dive:member:[a-z0-9][a-z0-9-]*$"},
    {"prefix": "dive:operator:", "class": "operator", "pattern": "^dive:operator:[a-z0-9][a-z0-9-]*$"},
    {"prefix": "dive:custodian:", "class": "custodian", "pattern": "^dive:custodian:[a-z0-9][a-z0-9-]*$", "declaration_pattern": "^dive:custodian:"},
    {"prefix": "dive:system:", "class": "system", "pattern": "^dive:system:[a-z0-9][a-z0-9-]*$"},
    {"prefix": "dive:ghost:", "class": "ghost", "pattern": "^dive:ghost:[a-z0-9][a-z0-9-]*$"}
  ]
}"#;

fn registry() -> Registry {
    Registry::from_json(PROFILE).expect("the test profile loads")
}

fn catalog() -> RoleCatalog {
    let mut catalog = RoleCatalog::new();
    catalog.declare(
        "member",
        RoleEntry::new(ScopeBand::Member, &["Portal", "User"], &[]),
    );
    catalog.declare(
        "operator",
        RoleEntry::new(
            ScopeBand::Operator,
            &["Portal", "User", "Customer"],
            &["write"],
        ),
    );
    catalog.declare(
        "custodian",
        RoleEntry::new(
            ScopeBand::Custodian,
            &["Portal", "User", "Customer", "Settings"],
            &["write", "delete"],
        ),
    );
    catalog.declare(
        "system",
        RoleEntry::new(ScopeBand::System, &["ALL"], &["write", "delete", "sudo"]),
    );
    // Declared in the catalog only: no identifier prefix, no separate defaults list. A catalog role
    // is a declared role.
    catalog.declare(
        "auditor",
        RoleEntry::new(ScopeBand::Custodian, &["Report"], &[]),
    );
    catalog
}

fn vocabulary() -> Vocabulary {
    Vocabulary::new(catalog())
}

fn grants(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

// --- bands ------------------------------------------------------------------

#[test]
fn every_band_parses_and_keeps_its_order() {
    for band in ScopeBand::ALL {
        assert_eq!(ScopeBand::parse(band.as_str()), Ok(band));
    }
    assert!(ScopeBand::Member < ScopeBand::Operator);
    assert!(ScopeBand::Operator < ScopeBand::Custodian);
    assert!(ScopeBand::Custodian < ScopeBand::System);
}

#[test]
fn an_unknown_band_is_refused_rather_than_ranked() {
    // The two reference implementations answer differently for this: one returns the top band (which
    // is the escalation bug) and the other returns the bottom. Neither is a rule to carry.
    let error = ScopeBand::parse("root").expect_err("an unknown band is not a band");
    assert!(format!("{error}").contains("unknown scope band"), "{error}");
    assert!(ScopeBand::parse("").is_err());
    assert!(
        ScopeBand::parse("SYSTEM").is_ok(),
        "case is not a different band"
    );
}

// --- resolution: four outcomes that must not collapse -----------------------

#[test]
fn a_bare_role_name_resolves_from_the_catalog() {
    let (vocabulary, registry) = (vocabulary(), registry());
    match vocabulary.resolve(&registry, "operator") {
        Resolution::Role { name, entry } => {
            assert_eq!(name, "operator");
            assert_eq!(entry.band, ScopeBand::Operator);
        }
        other => panic!("expected a role, got {other:?}"),
    }
}

#[test]
fn an_identifier_resolves_through_the_profile() {
    let (vocabulary, registry) = (vocabulary(), registry());
    match vocabulary.resolve(&registry, "dive:operator:ops-1") {
        Resolution::Role { name, entry } => {
            assert_eq!(name, "operator");
            assert_eq!(entry.band, ScopeBand::Operator);
        }
        other => panic!("expected a role, got {other:?}"),
    }
}

#[test]
fn a_refused_identifier_stays_a_refusal() {
    let (vocabulary, registry) = (vocabulary(), registry());
    match vocabulary.resolve(&registry, "urn:nowhere:x") {
        Resolution::Denied { code, .. } => assert_eq!(code, "I6/UNREGISTERED"),
        other => panic!("expected a profile refusal, got {other:?}"),
    }
}

#[test]
fn an_accepted_identifier_without_a_role_is_not_a_missing_role() {
    // A namespace declaration reaches the profile and is accepted there, but it names no role. That
    // is a different fact from "the catalog does not declare it", and an operator acts on them
    // differently: the first is a malformed grant, the second is a missing declaration.
    let (vocabulary, registry) = (vocabulary(), registry());
    match vocabulary.resolve(&registry, "dive:custodian:") {
        Resolution::NoRole { detail, .. } => assert!(detail.contains("DECLARATION"), "{detail}"),
        other => panic!("expected NoRole, got {other:?}"),
    }
}

#[test]
fn an_undeclared_class_is_unknown_not_denied() {
    // The profile accepts `dive:ghost:…` and calls its class `ghost`; the catalog has never heard of
    // it. That must not read as a profile refusal.
    let (vocabulary, registry) = (vocabulary(), registry());
    match vocabulary.resolve(&registry, "dive:ghost:thing") {
        Resolution::Unknown(name) => assert_eq!(name, "ghost"),
        other => panic!("expected Unknown, got {other:?}"),
    }
}

// --- no escalation (ported from tests/test_users.py) ------------------------

#[test]
fn test_member_cannot_grant_an_operator_role() {
    // ported: tests/test_users.py::test_member_cannot_grant_an_operator_role
    let (vocabulary, registry) = (vocabulary(), registry());
    let grantor = grants(&["member"]);
    let error = check_grant(
        &vocabulary,
        &registry,
        Grantor::Roles(&grantor),
        &grants(&["operator"]),
    )
    .expect_err("a member may not create an operator");
    assert!(
        format!("{error}").contains("at most what they hold"),
        "{error}"
    );
}

#[test]
fn test_operator_cannot_grant_a_custodian_role() {
    // ported: tests/test_users.py::test_operator_cannot_grant_a_custodian_role
    let (vocabulary, registry) = (vocabulary(), registry());
    let grantor = grants(&["operator"]);
    assert!(
        check_grant(
            &vocabulary,
            &registry,
            Grantor::Roles(&grantor),
            &grants(&["custodian"])
        )
        .is_err()
    );
}

#[test]
fn test_equal_scope_grant_is_allowed() {
    // ported: tests/test_users.py::test_equal_scope_grant_is_allowed
    let (vocabulary, registry) = (vocabulary(), registry());
    let grantor = grants(&["operator"]);
    let grant = check_grant(
        &vocabulary,
        &registry,
        Grantor::Roles(&grantor),
        &grants(&["operator"]),
    )
    .expect("equal scope is not escalation");
    assert_eq!(grant.band, ScopeBand::Operator);
    assert_eq!(grant.roles, vec!["operator"]);
}

#[test]
fn test_platform_actor_holds_full_scope() {
    // ported: tests/test_users.py::test_platform_actor_holds_full_scope
    let (vocabulary, registry) = (vocabulary(), registry());
    let grant = check_grant(
        &vocabulary,
        &registry,
        Grantor::Platform,
        &grants(&["system"]),
    )
    .expect("the platform acts as itself and holds every band");
    assert_eq!(grant.band, ScopeBand::System);
}

#[test]
fn test_set_role_refuses_a_role_the_catalog_does_not_declare() {
    // ported: tests/test_users.py::test_set_role_refuses_a_role_the_tenant_does_not_declare
    let (vocabulary, registry) = (vocabulary(), registry());
    let error = check_grant(
        &vocabulary,
        &registry,
        Grantor::Platform,
        &grants(&["SystemManager"]),
    )
    .expect_err("an undeclared role is refused");
    assert!(format!("{error}").contains("not declared"), "{error}");
}

#[test]
fn test_a_catalog_role_is_declared_even_if_nothing_else_lists_it() {
    // ported: tests/test_users.py::test_catalog_role_is_declared_even_if_not_a_tenant_default
    let (vocabulary, registry) = (vocabulary(), registry());
    let grantor = grants(&["custodian"]);
    let grant = check_grant(
        &vocabulary,
        &registry,
        Grantor::Roles(&grantor),
        &grants(&["auditor"]),
    )
    .expect("a declared role is grantable at its own band");
    assert_eq!(grant.band, ScopeBand::Custodian);
}

#[test]
fn a_grantor_holding_nothing_may_grant_only_member_scope() {
    let (vocabulary, registry) = (vocabulary(), registry());
    let none: Vec<String> = Vec::new();
    assert!(
        check_grant(
            &vocabulary,
            &registry,
            Grantor::Roles(&none),
            &grants(&["member"])
        )
        .is_ok()
    );
    assert!(
        check_grant(
            &vocabulary,
            &registry,
            Grantor::Roles(&none),
            &grants(&["operator"])
        )
        .is_err()
    );
}

// --- the must-fix: an unknown grantor role must fail closed -----------------

#[test]
fn an_unknown_grantor_role_denies_the_grant() {
    // This is the audit's finding. `users.py:60` ranks an unknown band as the highest, so a grantor
    // holding a role the catalog has never heard of can assign anything at all.
    let (vocabulary, registry) = (vocabulary(), registry());
    let grantor = grants(&["dive:ghost:thing"]);
    let error = check_grant(
        &vocabulary,
        &registry,
        Grantor::Roles(&grantor),
        &grants(&["system"]),
    )
    .expect_err("an unknown grantor role must not confer system scope");
    assert!(format!("{error}").contains("does not resolve"), "{error}");
    assert!(
        format!("{error}").contains("no privilege escalation"),
        "{error}"
    );
}

#[test]
fn an_unknown_grantor_role_cannot_even_grant_member_scope() {
    // The cheap case matters as much as the expensive one: fail-closed means the refusal does not
    // depend on what was asked for.
    let (vocabulary, registry) = (vocabulary(), registry());
    let grantor = grants(&["dive:ghost:thing"]);
    assert!(
        check_grant(
            &vocabulary,
            &registry,
            Grantor::Roles(&grantor),
            &grants(&["member"])
        )
        .is_err()
    );
}

#[test]
fn a_denied_grantor_identifier_denies_the_grant_with_the_profiles_code() {
    let (vocabulary, registry) = (vocabulary(), registry());
    let grantor = grants(&["urn:nowhere:x"]);
    let error = check_grant(
        &vocabulary,
        &registry,
        Grantor::Roles(&grantor),
        &grants(&["member"]),
    )
    .expect_err("a refused grantor identifier must not be treated as a band");
    assert!(format!("{error}").contains("I6/UNREGISTERED"), "{error}");
}

#[test]
fn a_grantor_role_that_names_no_role_denies_the_grant() {
    let (vocabulary, registry) = (vocabulary(), registry());
    let grantor = grants(&["dive:custodian:"]);
    let error = check_grant(
        &vocabulary,
        &registry,
        Grantor::Roles(&grantor),
        &grants(&["member"]),
    )
    .expect_err("a namespace declaration is not a held role");
    assert!(format!("{error}").contains("names no role"), "{error}");
}

#[test]
fn an_escalation_names_both_bands() {
    let (vocabulary, registry) = (vocabulary(), registry());
    let grantor = grants(&["member"]);
    let error = check_grant(
        &vocabulary,
        &registry,
        Grantor::Roles(&grantor),
        &grants(&["custodian"]),
    )
    .expect_err("escalation");
    let message = format!("{error}");
    assert!(
        message.contains("Custodian") && message.contains("Member"),
        "{message}"
    );
}

// --- the bundle (ported from tests/test_rar_iam_pipeline.py) ----------------

fn standing(level: u32, hp: f64) -> Standing {
    let mut attributes = BTreeMap::new();
    attributes.insert("str".to_owned(), 12);
    attributes.insert("int".to_owned(), 8);
    attributes.insert("con".to_owned(), 15);
    attributes.insert("per".to_owned(), 6);
    Standing {
        tethered: true,
        level,
        hp,
        attributes,
        class: "warrior".to_owned(),
    }
}

#[test]
fn test_rar_compiler_merges_roles_and_attributes() {
    // ported: tests/test_rar_iam_pipeline.py::test_rar_compiler_merges_erpnext_roles_and_habitica_attributes  [id-contract: mention]
    let (vocabulary, registry) = (vocabulary(), registry());
    let request = CompileRequest {
        subject: "dive:participant:alice".to_owned(),
        roles: grants(&["operator"]),
        standing: Some(standing(20, 50.0)),
        enforce_level_gate: false,
    };
    let bundle = compile(
        &vocabulary,
        &registry,
        &LevelThresholds::default(),
        &request,
    )
    .expect("compiles");
    assert_eq!(bundle.scope_ceiling, ScopeBand::Operator);
    assert_eq!(bundle.effective_scope, ScopeBand::Operator);
    assert_eq!(bundle.vitality, Vitality::Healthy);
    assert!(
        bundle.privileges.contains("read"),
        "{:?}",
        bundle.privileges
    );
    assert!(
        bundle.privileges.contains("write"),
        "{:?}",
        bundle.privileges
    );
    assert!(
        bundle.datatypes.contains("Customer"),
        "{:?}",
        bundle.datatypes
    );
}

#[test]
fn test_the_level_gate_caps_effective_scope_below_the_ceiling_until_leveled() {
    // ported: tests/test_rar_iam_pipeline.py::test_rar_level_gate_caps_effective_scope_below_ceiling_until_leveled
    let (vocabulary, registry) = (vocabulary(), registry());
    let thresholds = LevelThresholds::default();
    let at = |level: u32| {
        let request = CompileRequest {
            subject: "dive:participant:alice".to_owned(),
            roles: grants(&["custodian"]),
            standing: Some(standing(level, 50.0)),
            enforce_level_gate: true,
        };
        compile(&vocabulary, &registry, &thresholds, &request).expect("compiles")
    };
    let low = at(5);
    assert_eq!(low.scope_ceiling, ScopeBand::Custodian);
    assert_eq!(low.effective_scope, ScopeBand::Operator);
    let high = at(15);
    assert_eq!(high.effective_scope, ScopeBand::Custodian);
}

#[test]
fn test_the_hp_circuit_breaker_restricts_an_exhausted_principal() {
    // ported: tests/test_rar_iam_pipeline.py::test_rar_hp_vitality_circuit_breaker_restricts_exhausted_principal
    let (vocabulary, registry) = (vocabulary(), registry());
    let request = CompileRequest {
        subject: "dive:participant:bob".to_owned(),
        roles: grants(&["custodian"]),
        standing: Some(standing(20, 1.0)),
        enforce_level_gate: false,
    };
    let bundle = compile(
        &vocabulary,
        &registry,
        &LevelThresholds::default(),
        &request,
    )
    .expect("compiles");
    assert_eq!(bundle.vitality, Vitality::Exhausted);
    assert_eq!(bundle.effective_scope, ScopeBand::Member);
    assert_eq!(
        bundle.scope_ceiling,
        ScopeBand::Custodian,
        "the ceiling is a record, not a grant"
    );
    let caps = capabilities(&bundle);
    assert!(caps.contains("read"), "{caps:?}");
    assert!(
        !caps.contains("write"),
        "an exhausted principal keeps read only: {caps:?}"
    );
}

#[test]
fn an_untethered_principal_is_not_gated_by_a_level_it_has_not_got() {
    let (vocabulary, registry) = (vocabulary(), registry());
    let request = CompileRequest {
        subject: "dive:participant:service".to_owned(),
        roles: grants(&["operator"]),
        standing: None,
        enforce_level_gate: false,
    };
    let bundle = compile(
        &vocabulary,
        &registry,
        &LevelThresholds::default(),
        &request,
    )
    .expect("compiles");
    assert_eq!(bundle.vitality, Vitality::Untethered);
    assert_eq!(bundle.effective_scope, ScopeBand::Operator);
}

#[test]
fn a_role_that_does_not_resolve_refuses_the_compile() {
    let (vocabulary, registry) = (vocabulary(), registry());
    let request = CompileRequest {
        subject: "dive:participant:alice".to_owned(),
        roles: grants(&["dive:ghost:thing"]),
        standing: Some(standing(20, 50.0)),
        enforce_level_gate: false,
    };
    assert!(
        compile(
            &vocabulary,
            &registry,
            &LevelThresholds::default(),
            &request
        )
        .is_err()
    );
}

// --- the ACL decision -------------------------------------------------------

const RAIL: &str = "kv/data/tenant-1/";

fn bundle_for(roles: &[&str], standing: Option<Standing>) -> AuthorityBundle {
    let (vocabulary, registry) = (vocabulary(), registry());
    let request = CompileRequest {
        subject: "dive:participant:alice".to_owned(),
        roles: grants(roles),
        standing,
        enforce_level_gate: false,
    };
    compile(
        &vocabulary,
        &registry,
        &LevelThresholds::default(),
        &request,
    )
    .expect("compiles")
}

fn ask<'a>(
    bundle: &AuthorityBundle,
    path: &'a str,
    capability: &'a str,
    auth_role: Option<&'a str>,
    specs: &'a [CustomRoleSpec],
) -> rar_authority::AclDecision {
    evaluate_acl(
        bundle,
        &AclRequest {
            rail: RAIL,
            path,
            capability,
            auth_role,
            custom_specs: specs,
        },
    )
}

#[test]
fn a_path_outside_the_tenant_rail_is_denied() {
    // ported: tests/test_rar_iam_pipeline.py::test_step_3_openbao_rar_policy_jwt_role_and_acl_evaluation
    let bundle = bundle_for(&["operator"], Some(standing(20, 50.0)));
    let decision = ask(
        &bundle,
        "kv/data/tenant-2/datatypes/User/1",
        "read",
        None,
        &[],
    );
    assert!(!decision.allowed);
    assert!(
        decision.reason.contains("outside the tenant rail"),
        "{}",
        decision.reason
    );
}

#[test]
fn a_granted_datatype_path_is_allowed_and_an_ungranted_one_is_not() {
    let bundle = bundle_for(&["operator"], Some(standing(20, 50.0)));
    let granted = ask(
        &bundle,
        "kv/data/tenant-1/datatypes/Customer/7",
        "read",
        None,
        &[],
    );
    assert!(granted.allowed, "{}", granted.reason);
    let ungranted = ask(
        &bundle,
        "kv/data/tenant-1/datatypes/Invoice/7",
        "read",
        None,
        &[],
    );
    assert!(!ungranted.allowed);
    assert!(
        ungranted.reason.contains("do not cover"),
        "{}",
        ungranted.reason
    );
}

#[test]
fn a_privilege_the_bundle_does_not_carry_is_denied() {
    let bundle = bundle_for(&["member"], Some(standing(20, 50.0)));
    let decision = ask(
        &bundle,
        "kv/data/tenant-1/datatypes/User/1",
        "write",
        None,
        &[],
    );
    assert!(!decision.allowed);
    assert!(decision.reason.contains("not in"), "{}", decision.reason);
}

#[test]
fn an_exhausted_principal_keeps_read_and_loses_write() {
    // The circuit-breaker drops the bundle to member-band roles, so the datatypes it keeps are the
    // member band's and its privileges are read only. The operator band is not consulted at all.
    let bundle = bundle_for(&["member", "operator"], Some(standing(20, 1.0)));
    assert_eq!(
        bundle.roles,
        vec!["member"],
        "the operator role is not held while exhausted"
    );
    let read = ask(
        &bundle,
        "kv/data/tenant-1/datatypes/User/1",
        "read",
        None,
        &[],
    );
    assert!(read.allowed, "{}", read.reason);
    let write = ask(
        &bundle,
        "kv/data/tenant-1/datatypes/User/1",
        "write",
        None,
        &[],
    );
    assert!(!write.allowed, "{}", write.reason);
    // A datatype only the operator band authorises is gone with the band.
    let customer = ask(
        &bundle,
        "kv/data/tenant-1/datatypes/Customer/1",
        "read",
        None,
        &[],
    );
    assert!(!customer.allowed, "{}", customer.reason);
}

fn custom_spec() -> CustomRoleSpec {
    CustomRoleSpec {
        path: "custom/payments".to_owned(),
        role_name: "payments-role".to_owned(),
        required_scope: ScopeBand::Operator,
        required_privilege: Some("write".to_owned()),
        min_attribute: Some(("con".to_owned(), 10)),
        capabilities: vec!["read".to_owned(), "write".to_owned()],
    }
}

#[test]
fn test_a_custom_role_path_reflects_a_deny_without_that_auth_role() {
    // ported: tests/test_rar_iam_pipeline.py::test_step_3_custom_secret_role_reflected_deny_and_atomic_rollback
    let bundle = bundle_for(&["operator"], Some(standing(20, 50.0)));
    let specs = [custom_spec()];
    let denied = ask(
        &bundle,
        "kv/data/tenant-1/custom/payments/2026",
        "write",
        None,
        &specs,
    );
    assert!(!denied.allowed);
    assert!(
        denied.reason.contains("reflected deny"),
        "{}",
        denied.reason
    );

    let allowed = ask(
        &bundle,
        "kv/data/tenant-1/custom/payments/2026",
        "write",
        Some("payments-role"),
        &specs,
    );
    assert!(allowed.allowed, "{}", allowed.reason);
    assert!(allowed.reason.contains("custom role"), "{}", allowed.reason);
}

#[test]
fn a_custom_role_that_fails_its_standing_denies_rather_than_falling_through() {
    // The dangerous shape: a custom-governed path whose requirements fail must not fall through to
    // the standard datatype rule and be granted by it.
    let mut spec = custom_spec();
    spec.min_attribute = Some(("con".to_owned(), 40));
    let bundle = bundle_for(&["operator"], Some(standing(20, 50.0)));
    let specs = [spec];
    let decision = ask(
        &bundle,
        "kv/data/tenant-1/custom/payments/2026",
        "write",
        Some("payments-role"),
        &specs,
    );
    assert!(!decision.allowed);
    assert!(
        decision.reason.contains("standing attribute"),
        "{}",
        decision.reason
    );
}

#[test]
fn a_custom_role_is_denied_to_an_exhausted_principal() {
    let bundle = bundle_for(&["operator"], Some(standing(20, 1.0)));
    let specs = [custom_spec()];
    let decision = ask(
        &bundle,
        "kv/data/tenant-1/custom/payments/2026",
        "read",
        Some("payments-role"),
        &specs,
    );
    assert!(!decision.allowed);
    assert!(
        decision.reason.contains("vitality=exhausted"),
        "{}",
        decision.reason
    );
}

// --- entitlement scaling ----------------------------------------------------

fn profile() -> PlatformProfile {
    let mut scope_role_map = BTreeMap::new();
    scope_role_map.insert("member".to_owned(), "user".to_owned());
    scope_role_map.insert("operator".to_owned(), "staff".to_owned());
    scope_role_map.insert("custodian".to_owned(), "admin".to_owned());
    scope_role_map.insert("exhausted".to_owned(), "suspended".to_owned());

    let mut static_defaults = BTreeMap::new();
    static_defaults.insert("region".to_owned(), Field::Text("local".to_owned()));

    let mut quota = ScalingRule::linear("quota_mb", "con", 100, 10);
    quota.exhausted = Field::Int(0);
    let mut budget = ScalingRule::linear("max_budget_usd", "per", 0, 5);
    budget.is_float = true;
    budget.exhausted = Field::Float(0.0);
    let feature = ScalingRule {
        field: "premium_features".to_owned(),
        attribute: "int".to_owned(),
        mode: Mode::ThresholdBool,
        threshold: 10,
        min_scope_idx: 1,
        // A rule's privilege satisfies the threshold on its own, as the reference's does.
        privilege: Some("write".to_owned()),
        exhausted: Field::Bool(false),
        ..ScalingRule::linear("premium_features", "int", 0, 1)
    };
    let upgrade = ScalingRule {
        field: "role".to_owned(),
        attribute: "str".to_owned(),
        mode: Mode::RoleUpgrade,
        threshold: 10,
        upgrade_role: Some("veteran".to_owned()),
        ..ScalingRule::linear("role", "str", 0, 1)
    };

    PlatformProfile {
        platform: "example".to_owned(),
        min_enabled_scope_idx: 0,
        scope_role_map,
        static_defaults,
        rules: vec![quota, budget, feature, upgrade],
        ..PlatformProfile::default()
    }
}

#[test]
fn linear_entitlements_scale_with_standing() {
    // ported: tests/test_rar_iam_pipeline.py::test_platform_rar_registry_extensibility_and_cli_matrix
    let bundle = bundle_for(&["operator"], Some(standing(20, 50.0)));
    let standing = standing(20, 50.0);
    let entitlement = profile().evaluate(&bundle, Some(&standing));
    // con=15, base 100, multiplier 10 → 250
    assert_eq!(entitlement.get("quota_mb"), Some(&Field::Int(250)));
    // per=6, base 0, multiplier 5, float → 30.0
    assert_eq!(entitlement.get("max_budget_usd"), Some(&Field::Float(30.0)));
    assert_eq!(
        entitlement.get("role"),
        Some(&Field::Text("veteran".to_owned()))
    );
    assert_eq!(entitlement.get("enabled"), Some(&Field::Bool(true)));
    assert_eq!(
        entitlement.get("region"),
        Some(&Field::Text("local".to_owned()))
    );
}

#[test]
fn a_threshold_rule_respects_its_scope_floor() {
    let member = bundle_for(&["member"], Some(standing(20, 50.0)));
    let operator = bundle_for(&["operator"], Some(standing(20, 50.0)));
    let s = standing(20, 50.0);
    assert_eq!(
        profile()
            .evaluate(&member, Some(&s))
            .get("premium_features"),
        Some(&Field::Bool(false)),
        "the rule's scope floor is operator"
    );
    assert_eq!(
        profile()
            .evaluate(&operator, Some(&s))
            .get("premium_features"),
        Some(&Field::Bool(true)),
        "int=8 is below the threshold of 10, but the operator holds the write privilege"
    );
}

#[test]
fn an_exhausted_principal_gets_the_exhausted_values() {
    let bundle = bundle_for(&["custodian"], Some(standing(20, 1.0)));
    let s = standing(20, 1.0);
    let entitlement = profile().evaluate(&bundle, Some(&s));
    assert_eq!(entitlement.get("enabled"), Some(&Field::Bool(false)));
    assert_eq!(
        entitlement.get("role"),
        Some(&Field::Text("suspended".to_owned()))
    );
    assert_eq!(entitlement.get("quota_mb"), Some(&Field::Int(0)));
    assert_eq!(
        entitlement.get("premium_features"),
        Some(&Field::Bool(false))
    );
}

// --- metadata safety --------------------------------------------------------

#[test]
fn test_metadata_is_sanitised_and_injection_is_refused() {
    // ported: tests/test_rar_iam_pipeline.py::test_bao_metadata_sanitization_and_template_injection_guard
    assert_eq!(sanitize_metadata_value("*"), "ALL");
    assert_eq!(sanitize_metadata_value("tenant/1"), "tenant_1");
    assert_eq!(sanitize_metadata_value("a*b"), "a_b");
    assert_eq!(sanitize_metadata_value("  plain  "), "plain");

    let mut metadata = BTreeMap::new();
    metadata.insert("tenant".to_owned(), "tenant-1".to_owned());
    assert!(validate_metadata(&metadata).is_ok());

    let mut injected = BTreeMap::new();
    injected.insert("tenant".to_owned(), "tenant-1/*".to_owned());
    let error = validate_metadata(&injected).expect_err("a wildcard in metadata is an injection");
    assert!(format!("{error}").contains("METADATA_INJECTION"), "{error}");
}

#[test]
fn the_capability_set_is_the_stores_vocabulary_not_the_privilege_names() {
    // A privilege is a right a role confers; a capability is what a policy can name. `write` is not a
    // capability, and reporting it as one made every mutating request look denied.
    let member = bundle_for(&["member"], Some(standing(20, 50.0)));
    assert_eq!(
        capabilities(&member),
        ["list", "read"]
            .into_iter()
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
    );

    let operator = bundle_for(&["operator"], Some(standing(20, 50.0)));
    assert_eq!(
        capabilities(&operator),
        ["create", "list", "read", "update"]
            .into_iter()
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
    );

    let custodian = bundle_for(&["custodian"], Some(standing(20, 50.0)));
    assert!(
        capabilities(&custodian).contains("delete"),
        "{:?}",
        capabilities(&custodian)
    );

    // Exhausted: read and list, whatever the roles say.
    let exhausted = bundle_for(&["custodian"], Some(standing(20, 1.0)));
    assert_eq!(
        capabilities(&exhausted),
        ["list", "read"]
            .into_iter()
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
    );
}

// --- the review round: vitality, vocabulary, traversal ----------------------

#[test]
fn an_exhausted_principal_cannot_be_re_enabled_by_a_privilege() {
    // The override lowers the scope floor; it must not restore vitality. `read` is a privilege every
    // role carries, so an unguarded override switched every exhausted principal back on.
    let mut profile = profile();
    profile.min_enabled_scope_idx = 3;
    profile.enabled_by_privilege = Some("read".to_owned());
    let exhausted = bundle_for(&["operator"], Some(standing(20, 1.0)));
    let entitlement = profile.evaluate(&exhausted, Some(&standing(20, 1.0)));
    assert_eq!(entitlement.get("enabled"), Some(&Field::Bool(false)));
    assert_eq!(
        entitlement.get("role"),
        Some(&Field::Text("suspended".to_owned()))
    );
}

#[test]
fn an_exhausted_principal_cannot_be_re_enabled_by_an_attribute() {
    let mut profile = profile();
    profile.min_enabled_scope_idx = 3;
    profile.enabled_by_attr_threshold = Some(("str".to_owned(), 5));
    let exhausted = bundle_for(&["operator"], Some(standing(20, 1.0)));
    let entitlement = profile.evaluate(&exhausted, Some(&standing(20, 1.0)));
    assert_eq!(
        entitlement.get("enabled"),
        Some(&Field::Bool(false)),
        "str=12 clears the threshold and vitality still wins"
    );
}

#[test]
fn a_path_that_traverses_out_of_the_rail_is_denied() {
    let bundle = bundle_for(&["system"], Some(standing(20, 50.0)));
    for path in [
        "kv/data/tenant-1/datatypes/Customer/../../tenant-2/datatypes/Customer/7",
        "kv/data/tenant-1/./datatypes/Customer/1",
        "kv/data/tenant-1//datatypes/Customer/1",
    ] {
        let decision = ask(&bundle, path, "read", None, &[]);
        assert!(!decision.allowed, "{path} was allowed: {}", decision.reason);
        assert!(
            decision.reason.contains("empty or traversing"),
            "{}",
            decision.reason
        );
    }
}

#[test]
fn a_sibling_tenant_whose_name_shares_a_prefix_is_denied() {
    // `kv/data/tenant-1` must not prefix-match `kv/data/tenant-10`.
    let bundle = bundle_for(&["system"], Some(standing(20, 50.0)));
    let decision = ask(
        &bundle,
        "kv/data/tenant-10/datatypes/Customer/7",
        "read",
        None,
        &[],
    );
    assert!(!decision.allowed, "{}", decision.reason);
    assert!(
        decision.reason.contains("outside the tenant rail"),
        "{}",
        decision.reason
    );
}

#[test]
fn a_principal_with_no_hit_points_to_speak_of_is_exhausted() {
    // A missing or NaN vitality reading is not a healthy one.
    let (vocabulary, registry) = (vocabulary(), registry());
    for hp in [f64::NAN, 0.0, -1.0] {
        let request = CompileRequest {
            subject: "dive:participant:alice".to_owned(),
            roles: grants(&["custodian"]),
            standing: Some(standing(20, hp)),
            enforce_level_gate: false,
        };
        let bundle = compile(
            &vocabulary,
            &registry,
            &LevelThresholds::default(),
            &request,
        )
        .expect("compiles");
        assert_eq!(bundle.vitality, Vitality::Exhausted, "hp={hp}");
        assert_eq!(bundle.effective_scope, ScopeBand::Member);
    }
}
