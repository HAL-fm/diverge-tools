//! The ported behaviours, the refusal ladder, and the peer rules.
//!
//! Every test whose behaviour comes from the reference cites the source test it was ported from. The
//! tests after the ported block are this crate's own: they pin the fault ladder, the codes, the
//! rendering, and the peer set.

use tenant_boundary::{Boundary, Declaration, Field, Refusal, TenantContext};

const REALM: &str = "alpha-corp";
const SCOPE: &str = "tenants/alpha";
const SUBDOMAIN: &str = "alpha-fleet";
const NETWORK: &str = "net-alpha";

fn declared<'a>(
    realm: &'a str,
    scope: &'a str,
    subdomain: &'a str,
    network: &'a str,
    peers: &'a [&'a str],
) -> Declaration<'a> {
    Declaration {
        realm,
        scope,
        subdomain,
        network,
        peers,
    }
}

fn plain() -> Declaration<'static> {
    declared(REALM, SCOPE, SUBDOMAIN, NETWORK, &[])
}

fn refused(declaration: &Declaration<'_>) -> Refusal {
    TenantContext::validate(declaration).expect_err("a refused declaration")
}

fn accepted(declaration: &Declaration<'_>) -> TenantContext {
    TenantContext::validate(declaration).expect("an accepted declaration")
}

/// One value applied to each of the five fields in turn, with the rest of the declaration valid.
fn refusals_for(value: &str) -> [(Field, Refusal); 5] {
    [
        (
            Field::Realm,
            refused(&declared(value, SCOPE, SUBDOMAIN, NETWORK, &[])),
        ),
        (
            Field::Scope,
            refused(&declared(REALM, value, SUBDOMAIN, NETWORK, &[])),
        ),
        (
            Field::Subdomain,
            refused(&declared(REALM, SCOPE, value, NETWORK, &[])),
        ),
        (
            Field::Network,
            refused(&declared(REALM, SCOPE, SUBDOMAIN, value, &[])),
        ),
        (
            Field::Peer,
            refused(&declared(REALM, SCOPE, SUBDOMAIN, NETWORK, &[value])),
        ),
    ]
}

// ported: tests/test_context.py::test_tenant_execution_context_valid
#[test]
fn a_valid_declaration_becomes_a_context() {
    // The reference test also asserted a base URL and two request-path builders built from these
    // values. Those are a client's strings and are not ported (see the crate docs); everything the
    // boundary itself carries is asserted here.
    let context = accepted(&declared(
        REALM,
        SCOPE,
        SUBDOMAIN,
        NETWORK,
        &["net-shared-01", "net-shared-02"],
    ));

    assert_eq!(context.realm(), REALM);
    assert_eq!(context.scope(), SCOPE);
    assert_eq!(context.subdomain(), SUBDOMAIN);
    assert_eq!(context.network(), NETWORK);
    assert_eq!(context.peers().len(), 2);
    assert_eq!(context.tenant_id().to_string(), "alpha-corp::alpha-fleet");
}

// ported: tests/test_context.py::test_tenant_context_path_traversal_rejection
#[test]
fn path_traversal_is_refused_in_the_scope_and_the_realm() {
    let scope = refused(&declared(REALM, "tenants/../root", SUBDOMAIN, NETWORK, &[]));
    assert_eq!(scope.code(), "path_traversal");
    assert_eq!(scope.field(), Some(Field::Scope));

    let realm = refused(&declared(
        "../escaped-realm",
        SCOPE,
        SUBDOMAIN,
        NETWORK,
        &[],
    ));
    assert_eq!(realm.code(), "path_traversal");
    assert_eq!(realm.field(), Some(Field::Realm));
}

// ported: tests/test_context.py::test_tenant_context_invalid_subdomain
#[test]
fn an_invalid_subdomain_is_refused() {
    let refusal = refused(&declared(REALM, SCOPE, "-invalid_subdomain!", NETWORK, &[]));
    assert_eq!(refusal.code(), "invalid_grammar");
    assert_eq!(refusal.field(), Some(Field::Subdomain));
}

// ported: tests/test_context.py::test_tenant_context_self_peering_rejection
#[test]
fn a_network_cannot_be_its_own_peer() {
    let refusal = refused(&declared(REALM, SCOPE, SUBDOMAIN, "mesh-01", &["mesh-01"]));
    assert_eq!(refusal.code(), "self_peering");
    assert!(refusal.to_string().contains("mesh-01"), "{refusal}");
}

// ported: tests/test_context.py::test_tenant_context_cross_tenant_assertion
#[test]
fn a_context_refuses_to_assert_tenancy_with_another_tenant() {
    let alpha = accepted(&plain());
    let beta = accepted(&declared(
        "beta-corp",
        "tenants/beta",
        "beta-fleet",
        "net-beta",
        &[],
    ));

    let refusal = alpha
        .assert_same_tenant(&beta)
        .expect_err("a cross-tenant assertion");
    assert_eq!(refusal.code(), "cross_tenant");

    assert!(alpha.assert_same_tenant(&alpha).is_ok());
}

// ---------------------------------------------------------------------------------------------
// This crate's own tests.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_blank_value_is_refused_in_every_field() {
    for (field, refusal) in refusals_for("   ") {
        assert_eq!(refusal.code(), "blank_name", "{field}: {refusal}");
        assert_eq!(refusal.field(), Some(field));
    }
    for (field, refusal) in refusals_for("") {
        assert_eq!(refusal.code(), "blank_name", "{field}: {refusal}");
    }
}

#[test]
fn a_control_character_is_refused_in_every_field() {
    for (field, refusal) in refusals_for("alp\u{0}ha") {
        assert_eq!(refusal.code(), "control_character", "{field}");
        assert_eq!(refusal.field(), Some(field));
    }
    // A trailing newline is the case the reference let through: its patterns are end-anchored, and an
    // end anchor matches before a final newline. Refused here in every field.
    for (field, refusal) in refusals_for("alpha\n") {
        assert_eq!(refusal.code(), "control_character", "{field}");
    }
    for (field, refusal) in refusals_for("\talpha") {
        assert_eq!(refusal.code(), "control_character", "{field}");
    }
}

#[test]
fn a_non_ascii_value_is_refused_in_every_field() {
    for (field, refusal) in refusals_for("equipe-\u{e9}") {
        assert_eq!(refusal.code(), "non_ascii_name", "{field}");
    }
}

#[test]
fn path_traversal_is_refused_in_every_field() {
    for (field, refusal) in refusals_for("..") {
        assert_eq!(refusal.code(), "path_traversal", "{field}: {refusal}");
    }

    // A separator is traversal syntax in a field that has no legal separator. A scope path has legal
    // separators, so `a/b` is a scope and is tested as one below.
    for (field, refusal) in [
        (
            Field::Realm,
            refused(&declared("a/b", SCOPE, SUBDOMAIN, NETWORK, &[])),
        ),
        (
            Field::Subdomain,
            refused(&declared(REALM, SCOPE, "a/b", NETWORK, &[])),
        ),
        (
            Field::Network,
            refused(&declared(REALM, SCOPE, SUBDOMAIN, "a/b", &[])),
        ),
        (
            Field::Peer,
            refused(&declared(REALM, SCOPE, SUBDOMAIN, NETWORK, &["a/b"])),
        ),
    ] {
        assert_eq!(refusal.code(), "path_traversal", "{field}");
    }

    // The same value is a legal scope: one segment, one separator, one segment.
    let context = accepted(&declared(REALM, "a/b", SUBDOMAIN, NETWORK, &[]));
    assert_eq!(context.scope(), "a/b");
}

#[test]
fn an_over_long_value_is_refused_in_every_field() {
    let over = "a".repeat(129);
    for (field, refusal) in refusals_for(&over) {
        assert_eq!(refusal.code(), "name_too_long", "{field}");
    }
}

#[test]
fn a_value_the_pattern_does_not_admit_is_refused_in_every_field() {
    for (field, refusal) in refusals_for("a.b") {
        assert_eq!(refusal.code(), "invalid_grammar", "{field}");
        assert_eq!(refusal.field(), Some(field));
    }
}

#[test]
fn the_ladder_runs_before_the_grammar_so_the_fault_is_the_most_specific_one() {
    // Fails the identifier pattern as well, and is reported for the character, not the pattern.
    let refusal = refused(&declared("alpha\u{0}.corp", SCOPE, SUBDOMAIN, NETWORK, &[]));
    assert_eq!(refusal.code(), "control_character");

    // Fails the pattern as well, and is reported as traversal.
    let refusal = refused(&declared("alpha../corp", SCOPE, SUBDOMAIN, NETWORK, &[]));
    assert_eq!(refusal.code(), "path_traversal");

    // Blank is tested before the character class, so a value of spaces is blank and not a grammar
    // failure.
    let refusal = refused(&declared(REALM, SCOPE, "  ", NETWORK, &[]));
    assert_eq!(refusal.code(), "blank_name");
}

#[test]
fn a_refusal_renders_on_one_line_whatever_the_value_carries() {
    let refusal = refused(&declared("alpha\ncorp", SCOPE, SUBDOMAIN, NETWORK, &[]));
    let rendered = refusal.to_string();
    assert!(!rendered.contains('\n'), "{rendered}");
    assert!(rendered.contains("\\n"), "{rendered}");

    let refusal = refused(&declared(
        REALM,
        SCOPE,
        SUBDOMAIN,
        NETWORK,
        &["alpha\tcorp"],
    ));
    let rendered = refusal.to_string();
    assert!(!rendered.contains('\t'), "{rendered}");
    assert!(rendered.contains("\\t"), "{rendered}");
}

#[test]
fn every_refusal_carries_its_own_stable_code() {
    let cases = [
        (
            refused(&declared("", SCOPE, SUBDOMAIN, NETWORK, &[])),
            "blank_name",
        ),
        (
            refused(&declared("a\nb", SCOPE, SUBDOMAIN, NETWORK, &[])),
            "control_character",
        ),
        (
            refused(&declared("\u{e9}", SCOPE, SUBDOMAIN, NETWORK, &[])),
            "non_ascii_name",
        ),
        (
            refused(&declared("..", SCOPE, SUBDOMAIN, NETWORK, &[])),
            "path_traversal",
        ),
        (
            refused(&declared(&"a".repeat(65), SCOPE, SUBDOMAIN, NETWORK, &[])),
            "name_too_long",
        ),
        (
            refused(&declared("a.b", SCOPE, SUBDOMAIN, NETWORK, &[])),
            "invalid_grammar",
        ),
        (
            refused(&declared(REALM, SCOPE, SUBDOMAIN, NETWORK, &[NETWORK])),
            "self_peering",
        ),
    ];

    let mut codes: Vec<&str> = cases.iter().map(|(refusal, _)| refusal.code()).collect();
    for (refusal, expected) in &cases {
        assert_eq!(refusal.code(), *expected);
    }
    codes.sort_unstable();
    let distinct = codes.len();
    codes.dedup();
    assert_eq!(codes.len(), distinct, "codes are not distinct: {codes:?}");
}

#[test]
fn peers_are_deduplicated_and_ordered_by_identifier() {
    let context = accepted(&declared(
        REALM,
        SCOPE,
        SUBDOMAIN,
        NETWORK,
        &["net-b", "net-a", "net-b", "net-10", "net-2"],
    ));
    let names: Vec<&str> = context.peers().names().collect();
    assert_eq!(names, ["net-10", "net-2", "net-a", "net-b"]);
    assert_eq!(context.peers().to_string(), "[net-10, net-2, net-a, net-b]");
}

#[test]
fn peers_that_differ_only_in_surrounding_space_are_one_peer() {
    let context = accepted(&declared(
        REALM,
        SCOPE,
        SUBDOMAIN,
        NETWORK,
        &[" net-shared ", "net-shared"],
    ));
    assert_eq!(context.peers().len(), 1);
    assert!(context.peers().contains("net-shared"));
}

#[test]
fn a_peer_that_is_the_network_up_to_surrounding_space_is_self_peering() {
    let refusal = refused(&declared(REALM, SCOPE, SUBDOMAIN, "mesh-a", &[" mesh-a "]));
    assert_eq!(refusal.code(), "self_peering");
}

#[test]
fn identifiers_are_case_sensitive_so_a_peer_is_not_its_network_by_case() {
    let context = accepted(&declared(REALM, SCOPE, SUBDOMAIN, "mesh-a", &["MESH-A"]));
    assert_eq!(context.peers().len(), 1);
}

#[test]
fn the_cross_tenant_refusal_lists_every_differing_boundary_in_a_fixed_order() {
    let alpha = accepted(&plain());
    let gamma = accepted(&declared(
        "gamma-corp",
        "tenants/gamma",
        SUBDOMAIN,
        NETWORK,
        &[],
    ));

    match alpha
        .assert_same_tenant(&gamma)
        .expect_err("a cross-tenant assertion")
    {
        Refusal::CrossTenant { boundaries, .. } => {
            assert_eq!(boundaries, vec![Boundary::Realm, Boundary::Scope]);
        }
        other => panic!("expected a cross-tenant refusal, got {other:?}"),
    }
}

#[test]
fn the_cross_tenant_assertion_compares_only_the_identity_and_storage_scopes() {
    // Kept from the reference, quirk included: the routing subdomain, the network and the peers are
    // not compared, so two contexts that render different tenant identifiers still pass.
    let alpha = accepted(&plain());
    let other_subdomain = accepted(&declared(REALM, SCOPE, "other-fleet", NETWORK, &[]));
    assert!(alpha.assert_same_tenant(&other_subdomain).is_ok());
    assert_ne!(
        alpha.tenant_id().to_string(),
        other_subdomain.tenant_id().to_string()
    );

    let other_network = accepted(&declared(
        REALM,
        SCOPE,
        SUBDOMAIN,
        "net-other",
        &["net-peer"],
    ));
    assert!(alpha.assert_same_tenant(&other_network).is_ok());
}

#[test]
fn required_values_have_no_default() {
    // A declaration left empty is refused at the first field, not defaulted to anything.
    let refusal = refused(&Declaration::default());
    assert_eq!(refusal.code(), "blank_name");
    assert_eq!(refusal.field(), Some(Field::Realm));
}

#[test]
fn a_display_rendering_of_a_context_names_its_sorted_peer_set() {
    let context = accepted(&declared(
        REALM,
        SCOPE,
        SUBDOMAIN,
        NETWORK,
        &["net-b", "net-a"],
    ));
    assert_eq!(
        context.to_string(),
        "alpha-corp::alpha-fleet network=net-alpha scope=tenants/alpha peers=[net-a, net-b]"
    );
}

#[test]
fn a_peer_list_can_be_supplied_as_owned_strings() {
    let peers = vec!["net-b".to_owned(), "net-a".to_owned()];
    let set = tenant_boundary::Peers::validate(&peers).expect("a valid peer set");
    assert_eq!(set.len(), 2);
    assert_eq!(set.as_slice()[0].as_str(), "net-a");
    assert!(!set.is_empty());
}
