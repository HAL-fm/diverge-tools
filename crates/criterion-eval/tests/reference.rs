//! A reference: the criterion identifier, and the exact version its marker carries.
//!
//! contract s.2: identifiers carry generic roles and are classified by the naming profile rather than
//! by a pattern written in a crate.

use criterion_eval::{Error, Reference, Rules, Version};
use naming_profile::Profile;

fn rules() -> Rules {
    Rules::new(Profile::default_profile()).expect("the default profile declares the criterion role")
}

fn code<T>(result: Result<T, Error>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(error) => error.code(),
    }
}

// contract s.1 (row 34): the version travels in the identifier, so a citation names a revision rather
// than a name.
#[test]
fn a_marker_is_a_v_digit_run_and_the_reference_carries_it() {
    let reference = Reference::parse("diverge:criterion:fairness@v2").expect("a reference");
    assert_eq!(reference.id, "diverge:criterion:fairness");
    assert_eq!(reference.version.value(), 2);
    assert_eq!(reference.token(), "diverge:criterion:fairness@v2");
    assert_eq!(reference.to_string(), "diverge:criterion:fairness@v2");
    assert_eq!(Version::parse("@v2").expect("a marker").marker(), "v2");
    assert_eq!(Version::of(2).expect("a version").to_string(), "v2");
}

// contract s.1: an unversioned criterion is a reference a later revision can redefine underneath a
// past judgement.
#[test]
fn a_reference_without_a_marker_is_refused() {
    assert_eq!(
        code(Reference::parse("diverge:criterion:fairness")),
        "invalid_criterion"
    );
    assert_eq!(
        code(Reference::parse("diverge:criterion:fairness@2")),
        "invalid_criterion"
    );
    assert_eq!(
        code(Reference::parse("diverge:criterion:fairness@v")),
        "invalid_criterion"
    );
    assert_eq!(
        code(Reference::parse("diverge:criterion:fairness@vtwo")),
        "invalid_criterion"
    );
    assert_eq!(code(Reference::parse("@v2")), "invalid_criterion");
}

// gotcha: two spellings of one version are how one revision acquires two content addresses, so the
// marker has exactly one spelling. A first revision is `@v0`; a padded `@v00` is not.
#[test]
fn a_marker_with_a_leading_zero_is_refused() {
    for bad in [
        "diverge:criterion:fairness@v02",
        "diverge:criterion:fairness@v00",
        "diverge:criterion:fairness@v01",
    ] {
        assert_eq!(code(Reference::parse(bad)), "invalid_criterion", "{bad:?}");
    }
    assert_eq!(Version::parse("@v0").expect("a version").value(), 0);
}

// contract s.1 (row 34): a version a marker could not spell is refused rather than rendered into a
// token this crate would then refuse to read.
#[test]
fn a_version_a_marker_cannot_carry_is_refused() {
    assert_eq!(code(Version::of(1_000_000_000)), "invalid_criterion");
    assert_eq!(
        code(Reference::parse("diverge:criterion:fairness@v1000000000")),
        "invalid_criterion"
    );
    assert_eq!(
        Version::of(999_999_999)
            .expect("the largest version")
            .marker(),
        "v999999999"
    );
}

// contract s.2: the identifier before the marker is classified by the profile, under the criterion
// role and no other.
#[test]
fn a_reference_is_classified_by_the_profile() {
    let rules = rules();
    let reference = rules
        .reference("diverge:criterion:fairness@v2")
        .expect("a criterion reference");
    assert_eq!(reference.version.value(), 2);
    reference.check(&rules).expect("it classifies");
    for bad in [
        "diverge:participant:ada@v2",
        "diverge:event:task@v2",
        "fairness@v2",
        "diverge:criterion:Fairness@v2",
        "diverge:criterion:@v2",
    ] {
        assert_eq!(code(rules.reference(bad)), "invalid_criterion", "{bad:?}");
    }
}

// contract s.2: a human slug is normalised and then the profile, not this crate, says whether the
// result is an identifier.
#[test]
fn minting_a_slug_produces_a_versioned_criterion_reference() {
    let rules = rules();
    let reference = rules
        .mint("Fairness Score", Version::of(3).expect("a version"))
        .expect("a reference");
    assert_eq!(reference.id, "diverge:criterion:fairness-score");
    assert_eq!(reference.token(), "diverge:criterion:fairness-score@v3");
    assert_eq!(
        code(rules.mint("  ", Version::of(1).expect("a version"))),
        "invalid_criterion"
    );
}

// contract s.2: a role the profile does not declare cannot be classified, and an unclassified
// reference cannot be refused either.
#[test]
fn a_profile_without_the_criterion_role_is_refused() {
    let mut profile = Profile::default_profile();
    profile.roles.remove("criterion");
    assert_eq!(code(Rules::new(profile)), "undeclared_role");

    let mut profile = Profile::default_profile();
    profile.roles.remove("criterion");
    let error = Rules::with_schema(profile, "criterion-eval.criterion/v0")
        .expect_err("the role is missing");
    assert_eq!(error.code(), "undeclared_role");
}

// contract s.2: the schema tag is data, and a tag that is not <name>/v<digits> is not a tag.
#[test]
fn a_schema_tag_that_is_not_a_tag_is_refused() {
    assert_eq!(
        code(Rules::with_schema(Profile::default_profile(), "criterion")),
        "schema_violation"
    );
    assert_eq!(
        code(Rules::with_schema(Profile::default_profile(), " ")),
        "missing_field"
    );
    let rules = Rules::with_schema(Profile::default_profile(), "acme.standard/v4").expect("a tag");
    assert_eq!(rules.schema(), "acme.standard/v4");
    assert_eq!(rules.prefix().expect("a prefix"), "diverge:criterion:");
}
