//! Order independence, proved by enumeration rather than asserted in prose.
//!
//! The rule this file exists to defend: every output - the built context, the peer set, every
//! rendering, and above all *which refusal is reported when several things are wrong* - is a function
//! of the set of declared values and never of the order they were written in.
//!
//! The proof is exhaustive over the small lists these tests use: every permutation of the input is
//! built and the results are compared to each other. A validator that returned the first fault it met
//! would fail here on the second permutation.

use tenant_boundary::{Boundary, Declaration, Field, Refusal, TenantContext};

const REALM: &str = "alpha-corp";
const SCOPE: &str = "tenants/alpha";
const SUBDOMAIN: &str = "alpha-fleet";
const NETWORK: &str = "net-alpha";

fn declared<'a>(network: &'a str, peers: &'a [&'a str]) -> Declaration<'a> {
    Declaration {
        realm: REALM,
        scope: SCOPE,
        subdomain: SUBDOMAIN,
        network,
        peers,
    }
}

fn declared_with_realm<'a>(realm: &'a str, peers: &'a [&'a str]) -> Declaration<'a> {
    Declaration {
        realm,
        scope: SCOPE,
        subdomain: SUBDOMAIN,
        network: NETWORK,
        peers,
    }
}

/// Every permutation of a short list, by insertion: each element is removed, placed next, and put
/// back afterwards.
fn permutations<'a>(items: &[&'a str]) -> Vec<Vec<&'a str>> {
    fn walk<'a>(prefix: &mut Vec<&'a str>, rest: &mut Vec<&'a str>, out: &mut Vec<Vec<&'a str>>) {
        if rest.is_empty() {
            out.push(prefix.clone());
            return;
        }
        for index in 0..rest.len() {
            let item = rest.remove(index);
            prefix.push(item);
            walk(prefix, rest, out);
            prefix.pop();
            rest.insert(index, item);
        }
    }

    let mut out = Vec::new();
    let mut prefix = Vec::new();
    let mut rest = items.to_vec();
    walk(&mut prefix, &mut rest, &mut out);
    out
}

#[test]
fn the_permutation_helper_is_exhaustive() {
    // A wrong helper would make every test below vacuous, so the helper is tested first.
    let all = permutations(&["a", "b", "c"]);
    assert_eq!(all.len(), 6);
    let distinct: std::collections::BTreeSet<Vec<&str>> = all.iter().cloned().collect();
    assert_eq!(distinct.len(), 6);
    assert!(all.contains(&vec!["a", "b", "c"]));
    assert!(all.contains(&vec!["c", "b", "a"]));
    assert_eq!(permutations(&["a", "b", "c", "d"]).len(), 24);
}

#[test]
fn the_peer_set_and_every_rendering_are_independent_of_arrival_order() {
    let orders = permutations(&["net-c", "net-a", "net-b", "net-a"]);
    assert_eq!(orders.len(), 24);

    let mut rendered: Option<String> = None;
    for order in &orders {
        let context = TenantContext::validate(&declared(NETWORK, order)).expect("a valid peer set");

        // The set itself, and its rendering.
        assert_eq!(context.peers().len(), 3);
        assert_eq!(context.peers().to_string(), "[net-a, net-b, net-c]");

        // The context's own rendering, and the derived identifier.
        let line = context.to_string();
        assert_eq!(context.tenant_id().to_string(), "alpha-corp::alpha-fleet");
        match &rendered {
            None => rendered = Some(line),
            Some(first) => assert_eq!(first, &line, "rendering moved with the input order"),
        }

        // The iteration order, which is what a caller actually walks.
        let names: Vec<&str> = context.peers().names().collect();
        assert_eq!(names, ["net-a", "net-b", "net-c"]);
    }
}

#[test]
fn the_refusal_for_a_list_with_several_faults_is_identical_for_every_order() {
    // Three peers, two faults of different kinds and one good peer: the reported fault must not
    // depend on which faulty peer the loop met first.
    let orders = permutations(&["zz-bad/../x", "aa-\u{0}", "mm-ok"]);
    assert_eq!(orders.len(), 6);

    let mut first: Option<Refusal> = None;
    for order in &orders {
        let refusal =
            TenantContext::validate(&declared(NETWORK, order)).expect_err("a faulty peer list");

        assert_eq!(refusal.code(), "control_character", "{refusal}");
        assert_eq!(refusal.field(), Some(Field::Peer));

        // The value named is the lowest-sorting faulty one, `aa-<NUL>`, in every order.
        let rendered = refusal.to_string();
        assert!(rendered.contains("\"aa-\\0\""), "{rendered}");
        assert!(!rendered.contains("zz-bad"), "{rendered}");

        match &first {
            None => first = Some(refusal),
            Some(expected) => {
                assert_eq!(expected, &refusal, "the refusal moved with the input order");
                assert_eq!(expected.to_string(), rendered);
            }
        }
    }
}

#[test]
fn the_reported_faulty_peer_is_the_lowest_sorting_one_not_the_first_one() {
    // The same fault in both peers, so only the selection rule can distinguish them.
    for order in permutations(&["net-b/../y", "net-a/../x"]) {
        let refusal =
            TenantContext::validate(&declared(NETWORK, &order)).expect_err("a faulty peer list");
        assert_eq!(refusal.code(), "path_traversal");
        let rendered = refusal.to_string();
        assert!(rendered.contains("\"net-a/../x\""), "{rendered}");
        assert!(!rendered.contains("net-b"), "{rendered}");
    }
}

#[test]
fn field_precedence_is_fixed_and_survives_a_permuted_peer_list() {
    // The realm is faulty as well, and the realm is checked first in every order.
    for order in permutations(&["zz-bad/../x", "aa-\u{0}", "mm-ok"]) {
        let refusal = TenantContext::validate(&declared_with_realm("../escaped", &order))
            .expect_err("a declaration with several faults");
        assert_eq!(refusal.code(), "path_traversal");
        assert_eq!(refusal.field(), Some(Field::Realm));
    }
}

#[test]
fn two_faults_in_one_value_report_the_earlier_rung_of_the_ladder_in_every_order() {
    // `aa-..-x` carries traversal syntax and fails the pattern; it is reported as traversal, in every
    // order of a list that also carries a grammar fault that sorts later.
    for order in permutations(&["zz.a", "aa-..-x", "mm-ok"]) {
        let refusal =
            TenantContext::validate(&declared(NETWORK, &order)).expect_err("a faulty peer list");
        assert_eq!(refusal.code(), "path_traversal", "{refusal}");
        assert!(refusal.to_string().contains("aa-..-x"), "{refusal}");
    }
}

#[test]
fn the_cross_tenant_refusal_lists_boundaries_in_the_same_order_whichever_side_is_the_receiver() {
    let alpha = TenantContext::validate(&declared(NETWORK, &["net-shared"])).expect("a context");
    let gamma = TenantContext::validate(&Declaration {
        realm: "gamma-corp",
        scope: "tenants/gamma",
        subdomain: "gamma-fleet",
        network: "net-gamma",
        peers: &[],
    })
    .expect("a context");

    let forward = alpha
        .assert_same_tenant(&gamma)
        .expect_err("a cross-tenant assertion");
    let backward = gamma
        .assert_same_tenant(&alpha)
        .expect_err("a cross-tenant assertion");

    let boundaries = |refusal: &Refusal| match refusal {
        Refusal::CrossTenant { boundaries, .. } => boundaries.clone(),
        other => panic!("expected a cross-tenant refusal, got {other:?}"),
    };
    assert_eq!(
        boundaries(&forward),
        vec![Boundary::Realm, Boundary::Scope],
        "the boundary list is not in its stated order"
    );
    assert_eq!(boundaries(&forward), boundaries(&backward));
    assert_eq!(forward.code(), backward.code());
}

#[test]
fn a_single_fault_reports_the_same_refusal_however_the_declaration_is_built() {
    // The four single values are named fields rather than a list, so the only order a caller controls
    // is the peer list, and this is the case where the faulty value is not a peer at all.
    for order in permutations(&["net-b", "net-a", "net-c"]) {
        let first = TenantContext::validate(&Declaration {
            realm: "alpha corp",
            scope: SCOPE,
            subdomain: SUBDOMAIN,
            network: NETWORK,
            peers: &order,
        })
        .expect_err("a faulty realm");
        assert_eq!(first.code(), "invalid_grammar");
        assert_eq!(first.field(), Some(Field::Realm));
    }
}
