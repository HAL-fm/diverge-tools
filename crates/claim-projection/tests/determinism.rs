//! A merge must not depend on the order the claims arrive in.
//!
//! Every test here runs the same claims twice in opposite orders and compares the whole projection or
//! the whole refusal. Two tie-breaks used to fall back on iteration order: which basis a same-rank
//! candidate reported, and which source a self-conflict across several sources named.

mod support;

use claim_projection::{Basis, Projection, Refusal};
use support::{Principal, asserted, claim, derived, held, projector, subject};

/// The basis the projection reports for its single attribute.
fn only_basis(projection: &Projection) -> Basis {
    let attributes = projection.attributes();
    assert_eq!(attributes.len(), 1, "the fixture projects one attribute");
    attributes[0].basis()
}

/// Two candidates that agree on source, rank and value still have to agree on basis.
///
/// One source states the value in one claim and derives it in another, and the principal holds it, so
/// both candidates are admitted at the same rank with the same value. The only thing left to decide is
/// which basis to report, and a merge that answered "whichever came first" reported a different
/// `Projection` for the same claims in a different order.
#[test]
fn an_equal_rank_tie_reports_the_same_basis_in_both_arrival_orders() {
    let projector = projector(&[("access", &["role"])], &["directory"]);
    let principal = Principal::holding(vec![held("access", "role", "admin")]);
    let stated = claim("directory", "access", vec![asserted("role", "admin")]);
    let derived_backed = claim("directory", "access", vec![derived("role", "admin")]);

    let forward = projector
        .project(
            &subject(),
            &principal,
            &[stated.clone(), derived_backed.clone()],
        )
        .expect("the attribute is whitelisted and its source is ranked");
    let backward = projector
        .project(&subject(), &principal, &[derived_backed, stated])
        .expect("the attribute is whitelisted and its source is ranked");

    assert_eq!(forward, backward, "the same claims project the same way");
    assert_eq!(
        only_basis(&forward),
        only_basis(&backward),
        "the reported basis does not depend on arrival order"
    );
    assert_eq!(
        only_basis(&forward),
        Basis::Asserted,
        "the fixed order reports the source's own statement, which holds however verification went"
    );
}

/// A self-conflict inside one claim is refused, in either attribute order.
#[test]
fn a_self_conflict_inside_one_claim_is_refused_in_both_orders() {
    let projector = projector(&[("access", &["role"])], &["directory"]);
    let principal = Principal::holding_nothing();
    let admin_then_user = claim(
        "directory",
        "access",
        vec![asserted("role", "admin"), asserted("role", "user")],
    );
    let user_then_admin = claim(
        "directory",
        "access",
        vec![asserted("role", "user"), asserted("role", "admin")],
    );

    let first = projector
        .project(&subject(), &principal, &[admin_then_user])
        .expect_err("one claim cannot hold two values for one attribute");
    let second = projector
        .project(&subject(), &principal, &[user_then_admin])
        .expect_err("one claim cannot hold two values for one attribute");

    assert_eq!(first, second, "the same refusal in either order");
    assert_eq!(first.code(), "conflicting_values");
}

/// Within one claim, an asserted and a derived candidate for one value must agree on basis too.
///
/// The claim states the attribute and derives it at the same value, so both candidates share source,
/// rank and value inside a single claim: the same tie as across two claims, reached by a different
/// route, and equally unable to be decided by iteration order.
#[test]
fn a_same_claim_stating_and_deriving_one_value_reports_one_basis() {
    let projector = projector(&[("access", &["role"])], &["directory"]);
    let principal = Principal::holding(vec![held("access", "role", "admin")]);
    let stated_first = claim(
        "directory",
        "access",
        vec![asserted("role", "admin"), derived("role", "admin")],
    );
    let derived_first = claim(
        "directory",
        "access",
        vec![derived("role", "admin"), asserted("role", "admin")],
    );

    let forward = projector
        .project(&subject(), &principal, &[stated_first])
        .expect("the attribute is whitelisted and its source is ranked");
    let backward = projector
        .project(&subject(), &principal, &[derived_first])
        .expect("the attribute is whitelisted and its source is ranked");

    assert_eq!(forward, backward, "the same claim projects the same way");
    assert_eq!(
        only_basis(&forward),
        only_basis(&backward),
        "attribute order inside one claim does not decide the basis"
    );
    assert_eq!(only_basis(&forward), Basis::Asserted);
}

/// With several sources each contradicting themselves, the refusal names one of them deterministically.
///
/// The refusal carries the source, so returning on whichever conflicting pair the loop reached first
/// meant the same claims could be refused in the name of a different source on a different run. Every
/// conflicting source is collected now and the lowest-ranked is named.
#[test]
fn a_self_conflict_across_sources_names_the_lowest_ranked_in_both_arrival_orders() {
    let projector = projector(&[("access", &["role"])], &["directory", "registry"]);
    let principal = Principal::holding_nothing();
    let directory_admin = claim("directory", "access", vec![asserted("role", "admin")]);
    let directory_user = claim("directory", "access", vec![asserted("role", "user")]);
    let registry_admin = claim("registry", "access", vec![asserted("role", "admin")]);
    let registry_user = claim("registry", "access", vec![asserted("role", "user")]);

    let forward = [
        directory_admin.clone(),
        directory_user.clone(),
        registry_admin.clone(),
        registry_user.clone(),
    ];
    let backward = [
        registry_user,
        registry_admin,
        directory_user,
        directory_admin,
    ];

    let first = projector
        .project(&subject(), &principal, &forward)
        .expect_err("two sources each hold two values for one attribute");
    let second = projector
        .project(&subject(), &principal, &backward)
        .expect_err("two sources each hold two values for one attribute");

    assert_eq!(first, second, "the same refusal in either order");
    match &first {
        Refusal::ConflictingValues { source, .. } => {
            assert_eq!(
                source, "directory",
                "the lowest-ranked conflicting source is the one named"
            );
        }
        other => panic!("expected a conflicting-values refusal, got {other:?}"),
    }
}
