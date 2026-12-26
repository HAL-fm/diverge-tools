//! The reference's tests, at the seam, plus the boundaries they did not reach.
//!
//! Each ported test names the reference test it came from. The reference's CLI round-trip is ported to the
//! seam: what it proved was that a context signed in one process verifies in another, which here is a value
//! that survives its own serialisation.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use auth_context::{Algorithm, Claims, Error, IssuerRule, Signature, Signed, Signer, verify};
use canonical_json::Value;

use support::{
    AUDIENCE, CONTENT_KEY, ISSUER, NOW, claims, empty_seen, policy, signed, signer, table,
};

/// Verify with the shared policy, returning the code or `Ok`.
fn refuse(signed: &Signed) -> Result<(), String> {
    let table = table();
    verify(signed, &signer(), &policy(&table), None).map_err(|error| error.code().to_owned())?;
    Ok(())
}

// ported: tests/test_auth_context.py::TestHappyPath::test_a_signed_command_verifies_and_names_the_human
#[test]
fn a_signed_command_verifies_and_names_the_human() {
    let table = table();
    let verified = verify(&signed(), &signer(), &policy(&table), None).expect("a verified context");
    assert_eq!(verified.principal("platform"), "platform:user-1");
    assert_eq!(verified.command(), "/search find");
    assert_eq!(
        verified.parameters().get("query"),
        Some(&Value::Text("who is first".to_owned()))
    );
    assert_eq!(verified.subject(), "user-1");
}

// ported: tests/test_auth_context.py::TestHappyPath::test_capabilities_come_from_the_roles_table
#[test]
fn capabilities_come_from_the_roles_table() {
    let table = table();
    let verified = verify(&signed(), &signer(), &policy(&table), None).expect("a verified context");
    assert_eq!(verified.capabilities.depth, 2);
    assert_eq!(verified.capabilities.context_cap_tokens, 12_000);
    assert_eq!(verified.capabilities.granted_by, vec!["tester".to_owned()]);
}

// ported: tests/test_auth_context.py::TestHappyPath::test_the_canonical_form_excludes_the_signature
#[test]
fn the_canonical_form_excludes_the_signature() {
    let claims = claims();
    let signed = sign(claims.clone());
    assert_eq!(
        signed.canonical().expect("canonical bytes"),
        claims.canonical().expect("canonical bytes")
    );
    // And a signature written into the wire shape does not change what is covered.
    let rehydrated = Signed::from_value(&signed.to_value()).expect("a parsed context");
    assert_eq!(
        rehydrated.canonical().expect("canonical bytes"),
        claims.canonical().expect("canonical bytes")
    );
}

// ported: tests/test_auth_context.py::TestHappyPath::test_the_scope_is_inside_the_signed_bytes
#[test]
fn the_scope_is_inside_the_signed_bytes() {
    let canonical = claims().canonical().expect("canonical bytes");
    let text = String::from_utf8(canonical).expect("utf-8");
    assert!(
        text.starts_with(auth_context::DEFAULT_SCOPE),
        "the scope is not the domain prefix: {text}"
    );
    assert!(text.contains("\"signed_what\""), "{text}");
}

// ported: tests/test_auth_context.py::TestTampering::test_changing_the_command_breaks_the_signature
#[test]
fn changing_the_command_breaks_the_signature() {
    let mut tampered = signed();
    tampered.claims.command = "/search find --all".to_owned();
    assert_eq!(refuse(&tampered), Err("bad_signature".to_owned()));
}

// ported: tests/test_auth_context.py::TestTampering::test_adding_a_role_breaks_the_signature
#[test]
fn adding_a_role_breaks_the_signature() {
    let mut tampered = signed();
    tampered.claims.roles.insert("lead".to_owned());
    assert_eq!(refuse(&tampered), Err("bad_signature".to_owned()));
}

// ported: tests/test_auth_context.py::TestBinding::test_a_command_for_another_room_is_refused
#[test]
fn a_command_for_another_audience_is_refused() {
    let mut other = signed();
    other.claims.audience = "!other:example.test".to_owned();
    // Re-signed so the refusal is the binding and not the signature.
    let re_signed = support::sign(&other.claims);
    assert_eq!(refuse(&re_signed), Err("wrong_audience".to_owned()));
}

// ported: tests/test_auth_context.py::TestBinding::test_an_expired_command_is_refused
#[test]
fn an_expired_command_is_refused() {
    let table = table();
    let later = support::policy(&table);
    let later = auth_context::Policy {
        now: NOW + 200,
        ..later
    };
    let error = verify(&signed(), &signer(), &later, None).expect_err("a refusal");
    assert_eq!(error.code(), "expired");
    assert!(matches!(error, Error::Expired { .. }));
}

// ported: tests/test_auth_context.py::TestBinding::test_a_future_command_is_refused
#[test]
fn a_future_command_is_refused() {
    let table = table();
    let earlier = support::policy(&table);
    let earlier = auth_context::Policy {
        now: NOW - 60,
        ..earlier
    };
    let error = verify(&signed(), &signer(), &earlier, None).expect_err("a refusal");
    assert_eq!(error.code(), "not_yet_valid");
}

// ported: tests/test_auth_context.py::TestBinding::test_the_same_nonce_twice_is_refused
#[test]
fn the_same_nonce_twice_is_refused() {
    let table = table();
    let policy = support::policy(&table);
    let mut seen = empty_seen();
    verify(&signed(), &signer(), &policy, Some(&mut seen)).expect("the first use");
    let error = verify(&signed(), &signer(), &policy, Some(&mut seen)).expect_err("a replay");
    assert_eq!(error.code(), "replayed");
    assert_eq!(seen.len(), 1, "the nonce is remembered once");
}

// ported: tests/test_auth_context.py::TestBinding::test_an_issuer_outside_the_homeserver_is_refused
#[test]
fn an_issuer_outside_the_realm_is_refused() {
    let mut elsewhere = claims();
    elsewhere.issuer = "@gateway:elsewhere.test".to_owned();
    let re_signed = support::sign(&elsewhere);
    assert_eq!(refuse(&re_signed), Err("bad_issuer".to_owned()));
}

// ported: tests/test_auth_context.py::TestBinding::test_an_unsupported_version_is_refused
#[test]
fn an_unsupported_version_is_refused() {
    let mut other = claims();
    other.version = 2;
    let re_signed = support::sign(&other);
    assert_eq!(refuse(&re_signed), Err("unsupported_version".to_owned()));
}

// ported: tests/test_auth_context.py::TestBinding::test_a_different_scope_is_refused_before_verifying
#[test]
fn a_different_scope_is_refused() {
    let mut other = claims();
    other.scope = "another/v1".to_owned();
    let re_signed = support::sign(&other);
    assert_eq!(refuse(&re_signed), Err("unknown_scope".to_owned()));
}

// ported: tests/test_auth_context.py::TestBinding::test_content_without_the_key_is_refused
#[test]
fn content_without_the_key_is_refused() {
    let empty: BTreeMap<String, Value> = BTreeMap::new();
    let error = Signed::from_content(&Value::object(empty), CONTENT_KEY).expect_err("a refusal");
    assert_eq!(error.code(), "missing_context");
    assert!(error.to_string().contains(CONTENT_KEY), "{error}");
}

// ported: tests/test_auth_context.py::TestBinding::test_a_public_caller_may_not_plan_a_story
#[test]
fn a_public_caller_may_not_plan_a_story() {
    let mut public = claims();
    public.roles = ["public".to_owned()].into_iter().collect();
    public.command = "/story plan".to_owned();
    let re_signed = support::sign(&public);
    match verify(&re_signed, &signer(), &policy(&table()), None) {
        Err(error @ Error::CommandNotAllowed { .. }) => {
            assert_eq!(error.code(), "command_not_allowed");
            assert!(error.to_string().contains("/story plan"), "{error}");
        }
        other => panic!("expected a command refusal, got {other:?}"),
    }
}

// ported: tests/test_auth_context.py::TestTampering::test_a_forged_signature_is_refused
#[test]
fn a_forged_signature_is_refused() {
    let mut forged = signed();
    forged.signature = Signature::parse(&"0".repeat(64)).expect("64 hex characters");
    assert_eq!(refuse(&forged), Err("bad_signature".to_owned()));
}

// ported: tests/test_auth_context.py::TestCli::test_sign_then_verify_with_the_mock
#[test]
fn a_context_survives_its_own_serialisation() {
    // The reference's CLI test proved that a context signed in one process verifies in another. At this seam
    // the same property is a value that round-trips through its wire shape.
    let signed = signed();
    let wire = signed.to_value();
    let parsed = Signed::from_value(&wire).expect("a parsed context");
    assert_eq!(parsed, signed);
    verify(&parsed, &signer(), &policy(&table()), None).expect("the parsed context verifies");

    let content = Value::object([(CONTENT_KEY.to_owned(), wire)]);
    let from_content = Signed::from_content(&content, CONTENT_KEY).expect("a parsed context");
    verify(&from_content, &signer(), &policy(&table()), None).expect("it verifies too");
}

// --- boundaries -----------------------------------------------------------

#[test]
fn the_expiry_threshold_is_inclusive_of_the_skew() {
    // The reference: expired only when `now > expires_at + skew`.
    let table = table();
    let base = support::policy(&table);
    let at_threshold = auth_context::Policy {
        now: NOW + 120 + 30,
        ..base.clone()
    };
    verify(&signed(), &signer(), &at_threshold, None).expect("the threshold itself is still valid");

    let past = auth_context::Policy {
        now: NOW + 120 + 31,
        ..base
    };
    assert_eq!(
        verify(&signed(), &signer(), &past, None)
            .expect_err("a refusal")
            .code(),
        "expired"
    );
}

#[test]
fn the_not_yet_valid_threshold_is_inclusive_of_the_skew() {
    let table = table();
    let base = support::policy(&table);
    let at_threshold = auth_context::Policy {
        now: NOW - 30,
        ..base.clone()
    };
    verify(&signed(), &signer(), &at_threshold, None).expect("the threshold itself is still valid");

    let earlier = auth_context::Policy {
        now: NOW - 31,
        ..base
    };
    assert_eq!(
        verify(&signed(), &signer(), &earlier, None)
            .expect_err("a refusal")
            .code(),
        "not_yet_valid"
    );
}

#[test]
fn expiry_is_reported_before_a_bad_signature() {
    // The reference settled the cheap facts first, and a consumer learns the cheapest true thing.
    let table = table();
    let late = auth_context::Policy {
        now: NOW + 400,
        ..support::policy(&table)
    };
    let mut forged = signed();
    forged.signature = Signature::parse(&"0".repeat(64)).expect("hex");
    assert_eq!(
        verify(&forged, &signer(), &late, None)
            .expect_err("a refusal")
            .code(),
        "expired"
    );
}

#[test]
fn an_empty_subject_is_refused() {
    // The reference never looked at the subject, so a context naming nobody verified.
    let mut nameless = claims();
    nameless.subject = String::new();
    let error = nameless.sign(&signer()).expect_err("signing refuses it");
    assert_eq!(error.code(), "empty_subject");

    // And a parsed context that skipped the signing path is refused the same way.
    let mut tampered = signed();
    tampered.claims.subject = "   ".to_owned();
    assert_eq!(refuse(&tampered), Err("empty_subject".to_owned()));
}

#[test]
fn a_whitespace_issuer_is_refused() {
    let mut blank = claims();
    blank.issuer = "   ".to_owned();
    assert_eq!(
        blank
            .sign(&signer())
            .expect_err("signing refuses it")
            .code(),
        "bad_issuer"
    );
    let mut tampered = signed();
    tampered.claims.issuer = " ".to_owned();
    assert_eq!(refuse(&tampered), Err("bad_issuer".to_owned()));
}

#[test]
fn a_missing_nonce_is_refused_with_its_own_code() {
    // The reference reported this as `unsupported_version`, which sends a reader to the wrong place.
    let mut without = claims();
    without.nonce = String::new();
    assert_eq!(
        without
            .sign(&signer())
            .expect_err("signing refuses it")
            .code(),
        "missing_nonce"
    );

    let mut tampered = signed();
    tampered.claims.nonce = String::new();
    // Signed after the edit so the refusal is the nonce and not the tag.
    tampered.signature = signer()
        .sign(
            "agent-gateway",
            &tampered.claims.canonical().expect("bytes"),
        )
        .expect("a tag");
    assert_eq!(refuse(&tampered), Err("missing_nonce".to_owned()));
}

#[test]
fn an_unknown_algorithm_is_refused_before_the_comparison() {
    for name in ["sha1", "ed25519", "hmac-sha512", ""] {
        assert_eq!(
            Algorithm::parse(name).expect_err("a refusal").code(),
            "unknown_algorithm",
            "{name}"
        );
    }
    assert_eq!(
        Algorithm::parse("HMAC-SHA256").expect("case is transport"),
        Algorithm::HmacSha256
    );

    // The refusal lives where the name enters the crate, not in the comparison: `Algorithm` has one
    // variant, so a verifier that disagrees with a deployment's configuration cannot be constructed. The
    // test above is the reachable one; a second algorithm moves the check into `verify`, beside the
    // signature check it gates.
}

#[test]
fn an_empty_key_is_refused() {
    assert_eq!(
        auth_context::HmacSha256::new(&[])
            .expect_err("a refusal")
            .code(),
        "missing_key"
    );
}

#[test]
fn a_malformed_payload_is_refused_with_its_own_code() {
    let cases: &[(&str, &str)] = &[
        (r#"{"v":1}"#, "malformed_payload"),
        (r#"{"v":"1"}"#, "malformed_payload"),
        (
            r#"{"v":1,"issuer":"@a:b","key_id":"k","subject":"s","roles":"tester","command":"c","audience":"a","txn_id":"t","nonce":"n","issued_at":1,"expires_at":2,"signed_what":"w"}"#,
            "malformed_payload",
        ),
        (
            r#"{"v":1,"issuer":"@a:b","key_id":"k","subject":"s","command":"c","audience":"a","txn_id":"t","nonce":"n","issued_at":"soon","expires_at":2,"signed_what":"w"}"#,
            "malformed_payload",
        ),
        (
            r#"{"v":1,"issuer":"@a:b","key_id":"k","subject":"s","command":"c","audience":"a","txn_id":"t","nonce":"n","issued_at":1,"expires_at":2,"signed_what":"w","extra":true}"#,
            "malformed_payload",
        ),
        (
            r#"{"v":9,"issuer":"@a:b","key_id":"k","subject":"s","command":"c","audience":"a","txn_id":"t","nonce":"n","issued_at":1,"expires_at":2,"signed_what":"w"}"#,
            "unsupported_version",
        ),
        ("[]", "malformed_payload"),
    ];
    for (text, expected) in cases {
        let value = canonical_json::from_json(text).expect("valid json");
        let error = Claims::from_value(&value).expect_err("a refusal");
        assert_eq!(error.code(), *expected, "{text}");
    }
}

#[test]
fn an_unsigned_context_is_refused() {
    let value = claims().to_value();
    let error = Signed::from_value(&value).expect_err("a refusal");
    assert_eq!(error.code(), "bad_signature");
    assert!(error.to_string().contains("unsigned"), "{error}");

    let mut with_bad_tag = value;
    if let Value::Object(map) = &mut with_bad_tag {
        map.insert("signature".to_owned(), Value::Text("nope".to_owned()));
    }
    assert_eq!(
        Signed::from_value(&with_bad_tag)
            .expect_err("a refusal")
            .code(),
        "bad_signature"
    );
}

#[test]
fn signing_refuses_what_verification_would_refuse() {
    // A producer that signs an unverifiable context makes a broken producer look like a broken consumer.
    let mut empty_key = claims();
    empty_key.key_id = String::new();
    assert_eq!(
        empty_key.sign(&signer()).expect_err("a refusal").code(),
        "malformed_payload"
    );

    let mut backwards = claims();
    backwards.expires_at = backwards.issued_at;
    assert_eq!(
        backwards.sign(&signer()).expect_err("a refusal").code(),
        "malformed_payload"
    );
}

#[test]
fn a_float_in_the_parameters_cannot_be_canonicalised() {
    let mut with_float = claims();
    with_float
        .parameters
        .insert("ratio".to_owned(), Value::Float(0.5));
    let error = with_float.sign(&signer()).expect_err("a refusal");
    assert_eq!(error.code(), "malformed_payload");
    assert!(error.to_string().contains("ratio"), "{error}");
}

#[test]
fn the_issuer_rule_is_the_deployments() {
    // The reference compiled one realm in. A crate for one realm is a crate nobody else can use.
    let rule = IssuerRule::new("@", ":example.test");
    assert!(rule.accepts(ISSUER));
    assert!(!rule.accepts("@gateway:elsewhere.test"));
    assert!(!rule.accepts("gateway:example.test"));
    assert!(!rule.accepts("@:example.test.example.test"));

    let other_realm = IssuerRule::new("@", ":another.test");
    let table = table();
    let mut policy = support::policy(&table);
    policy.issuer = other_realm;
    assert_eq!(
        verify(&signed(), &signer(), &policy, None)
            .expect_err("a refusal")
            .code(),
        "bad_issuer"
    );
}

#[test]
fn an_audience_boundary_is_not_prefix_matched() {
    // `!room:example.test` must not accept `!room:example.test-2`.
    let mut sibling = claims();
    sibling.audience = format!("{AUDIENCE}-2");
    let re_signed = support::sign(&sibling);
    assert_eq!(refuse(&re_signed), Err("wrong_audience".to_owned()));
}

#[test]
fn a_context_with_no_roles_falls_back_to_the_tables_default() {
    let mut nobody = claims();
    nobody.roles = BTreeSet::new();
    let re_signed = support::sign(&nobody);
    let table = table();
    let verified =
        verify(&re_signed, &signer(), &policy(&table), None).expect("a verified context");
    assert_eq!(verified.capabilities.depth, 1, "the default role's depth");
    assert!(
        verified.capabilities.granted_by.is_empty(),
        "no role granted this"
    );
    assert_eq!(
        verified.command(),
        "/search find",
        "which the default allows"
    );
}

fn sign(claims: Claims) -> Signed {
    support::sign(&claims)
}
