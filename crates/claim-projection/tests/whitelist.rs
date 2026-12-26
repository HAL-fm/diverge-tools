//! The whitelist, and the one thing it has to get right: a name it does not declare is not in the
//! output.
//!
//! Every test here is about a name that is *absent*, and about the difference between "absent because
//! nothing said it" and "absent because the whitelist never looked". The crate makes the second one
//! structural - the loop that builds the output is a loop over the declared qualifiers - so the tests
//! here check the consequence: no value, no qualifier, no entry, and for the declared-but-unclaimed
//! attribute, no default.
//!
//! These are tests for a new crate, not a port: there is no reference implementation to cite.

mod support;

use claim_projection::Value;
use support::*;

#[test]
fn an_attribute_the_whitelist_does_not_declare_never_appears() {
    // The claim carries two attributes of a declared group. Only one of the two names is declared.
    let projector = projector(&[("identity", &["role"])], &["directory"]);
    let claims = vec![claim(
        "directory",
        "identity",
        vec![
            asserted("role", "admin"),
            asserted("mailbox", "operator@example.test"),
        ],
    )];

    let projection = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect("a projection over a declared group is produced");

    assert_eq!(projection.len(), 1);
    assert_eq!(
        projection.attributes()[0].qualifier().to_string(),
        "identity/role"
    );
    assert_eq!(
        projected(&projection, "identity", "mailbox"),
        None,
        "an attribute the whitelist does not declare has no entry"
    );
    assert!(
        projection
            .attributes()
            .iter()
            .all(|entry| entry.value() != &Value::text("operator@example.test")),
        "the undeclared value is nowhere in the output, not blanked and not carried along"
    );
}

#[test]
fn a_group_the_whitelist_does_not_declare_is_never_read() {
    let projector = projector(&[("identity", &["role"])], &["directory"]);
    let claims = vec![claim(
        "directory",
        "personnel",
        vec![asserted("salary", "high"), asserted("role", "admin")],
    )];

    let projection = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect("an undeclared group is not a refusal, it is simply not projected");

    assert!(
        projection.is_empty(),
        "no group was declared, so no attribute of any group reaches the output"
    );
    assert!(
        projection.stripped().is_empty(),
        "an undeclared group is never reached, so there is nothing to report as stripped either"
    );
}

#[test]
fn an_attribute_declared_under_one_group_is_not_declared_under_another() {
    // `role` is declared, but under `identity`. The same name in another group is another qualifier.
    let projector = projector(&[("identity", &["role"])], &["directory"]);
    let claims = vec![claim(
        "directory",
        "assignment",
        vec![asserted("role", "admin")],
    )];

    let projection = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect("a projection");

    assert!(projection.is_empty());
    assert_eq!(projected(&projection, "assignment", "role"), None);
}

#[test]
fn a_whitelisted_attribute_no_claim_carries_is_absent_and_not_defaulted() {
    let projector = projector(&[("identity", &["role", "team"])], &["directory"]);
    let claims = vec![claim(
        "directory",
        "identity",
        vec![asserted("role", "admin")],
    )];

    let projection = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect("a projection");

    assert_eq!(projection.len(), 1);
    assert_eq!(projected(&projection, "identity", "team"), None);
    assert_eq!(
        projection.get(&group("identity"), &attribute("team")),
        None,
        "a whitelist says a name may appear; it never says a value exists for it"
    );
}

#[test]
fn a_claim_about_nothing_declared_projects_an_empty_output_rather_than_a_refusal() {
    // Silence is not an error: the caller may claim more than this projection was told to carry.
    let projector = projector(&[("identity", &["role"])], &["directory"]);
    let claims = vec![claim("directory", "identity", vec![asserted("other", "x")])];

    let projection = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect("a projection");

    assert!(projection.is_empty());
    assert_eq!(projection.subject(), &subject());
}

#[test]
fn the_projection_is_ordered_by_group_and_then_by_attribute() {
    // The output order is the whitelist's order, not the claims' order, so two runs over the same
    // declaration cannot present the same projection differently.
    let projector = projector(
        &[
            ("subject.placement", &["team", "slot"]),
            ("identity", &["role"]),
        ],
        &["directory"],
    );
    let claims = vec![
        claim(
            "directory",
            "subject.placement",
            vec![asserted("team", "core"), asserted("slot", "a1")],
        ),
        claim("directory", "identity", vec![asserted("role", "admin")]),
    ];

    let projection = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect("a projection");

    let order: Vec<String> = projection
        .attributes()
        .iter()
        .map(|entry| entry.qualifier().to_string())
        .collect();
    assert_eq!(
        order,
        [
            "identity/role",
            "subject.placement/slot",
            "subject.placement/team"
        ]
    );
}

#[test]
fn a_dotted_group_name_is_one_name() {
    // The naming layer's roles are dotted, so a group may be. `subject.placement` is one segment and
    // therefore one group, not a group `subject` holding an attribute `placement`.
    let projector = projector(&[("subject.placement", &["slot"])], &["directory"]);
    let claims = vec![claim(
        "directory",
        "subject.placement",
        vec![asserted("slot", "a1")],
    )];

    let projection = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect("a projection");

    assert_eq!(
        projection.attributes()[0].group().as_str(),
        "subject.placement"
    );
    assert_eq!(
        projection.attributes()[0].attribute().as_str(),
        "slot",
        "the dot belongs to the group, not to the attribute"
    );
}
