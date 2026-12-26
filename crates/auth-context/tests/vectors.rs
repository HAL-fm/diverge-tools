//! The port against the reference's own answers.
//!
//! `scripts/ref-auth-context/main.py` runs 31 cases through the reference module (copied with its deployment
//! constants neutralised, named in that file's header). `tests/vectors/reference.json` is that run. Each case
//! below states its input, asserts the **reference's** recorded answer against the file, then asserts the
//! port's — and the two serialisation cases assert the exact bytes and tag the port must produce.
//!
//! The reference's `discord_user_id` is this crate's `subject`, and its `room_id` is `audience`; those
//! renames are why the behaviour cases are graded on outcomes and capabilities rather than on bytes.
//!
//! Regenerate with:
//!     python3 scripts/ref-auth-context/main.py > crates/auth-context/tests/vectors/reference.json

mod support;

use std::collections::{BTreeMap, BTreeSet};

use auth_context::{
    Capabilities, CapabilityTable, Claims, Error, Signature, Signed, Signer, capabilities_for,
    command_allowed, verify,
};
use canonical_json::Value;
use serde_json::json;

use support::{AUDIENCE, CONTENT_KEY, ISSUER, NOW, claims, policy, signed, signer, table};

fn vectors() -> serde_json::Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/reference.json");
    let text = std::fs::read_to_string(path).expect("the reference vectors");
    serde_json::from_str(&text).expect("valid json")
}

fn case<'a>(vectors: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    vectors["cases"]
        .as_array()
        .expect("a case list")
        .iter()
        .find(|case| case["case"] == json!(name))
        .unwrap_or_else(|| panic!("the reference has no case {name:?}"))
}

fn recorded_reason(case: &serde_json::Value) -> Option<String> {
    case["reason"].as_str().map(ToOwned::to_owned)
}

fn recorded_capabilities(case: &serde_json::Value) -> Capabilities {
    let caps = &case["capabilities"];
    Capabilities {
        depth: u32::try_from(caps["depth"].as_u64().expect("a depth")).expect("a u32"),
        context_cap_tokens: u32::try_from(caps["context_cap_tokens"].as_u64().expect("a cap"))
            .expect("a u32"),
        commands: caps["commands"]
            .as_array()
            .expect("a command list")
            .iter()
            .map(|command| command.as_str().expect("a string").to_owned())
            .collect(),
        granted_by: caps["granted_by"]
            .as_array()
            .expect("a grant list")
            .iter()
            .map(|role| role.as_str().expect("a string").to_owned())
            .collect(),
    }
}

/// The one reason the port renames, because the reference's name is the deployment's vocabulary.
///
/// Every other case must match the reference exactly; this is the register of deliberate divergence, in one
/// place, so a second rename cannot creep in unremarked.
fn renamed(reference: &str) -> Option<&'static str> {
    match reference {
        "wrong_room" => Some("wrong_audience"),
        _ => None,
    }
}

/// Assert a refusal: the reference's recorded reason and the port's code agree, allowing for a rename.
fn refused(vectors: &serde_json::Value, name: &str, result: Result<(), Error>) {
    let case = case(vectors, name);
    let expected =
        recorded_reason(case).unwrap_or_else(|| panic!("{name}: the reference did not refuse"));
    let expected_port = renamed(&expected).unwrap_or(&expected);
    let actual = result.expect_err("the port must refuse").code().to_owned();
    assert_eq!(
        actual, expected_port,
        "{name} (reference said {expected:?})"
    );
}

fn verified(
    vectors: &serde_json::Value,
    name: &str,
    result: Result<auth_context::Verified, Error>,
) {
    let case = case(vectors, name);
    assert_eq!(
        case["outcome"].as_str(),
        Some("verified"),
        "{name}: the reference did not verify"
    );
    let actual = result.unwrap_or_else(|error| panic!("{name}: the port refused with {error}"));
    assert_eq!(
        actual.capabilities,
        recorded_capabilities(case),
        "{name}: capabilities differ"
    );
    assert_eq!(
        actual.command(),
        case["command"].as_str().expect("a command"),
        "{name}: command differs"
    );
}

fn run(
    signed: &Signed,
    now: i64,
    audience: &str,
    seen: Option<&mut BTreeSet<String>>,
) -> Result<auth_context::Verified, Error> {
    let table = table();
    let mut configured = policy(&table);
    configured.now = now;
    configured.audience = audience;
    verify(signed, &signer(), &configured, seen)
}

fn as_result(result: Result<auth_context::Verified, Error>) -> Result<(), Error> {
    result.map(|_| ())
}

#[test]
fn the_port_reproduces_the_reference_behaviour_cases() {
    let vectors = vectors();

    verified(
        &vectors,
        "a_signed_command_verifies_and_names_the_human",
        run(&signed(), NOW + 10, AUDIENCE, None),
    );
    verified(
        &vectors,
        "capabilities_come_from_the_roles_table",
        run(&signed(), NOW + 10, AUDIENCE, None),
    );

    let mut tampered = signed();
    tampered.claims.command = "/search find --all".to_owned();
    refused(
        &vectors,
        "changing_the_command_breaks_the_signature",
        as_result(run(&tampered, NOW + 10, AUDIENCE, None)),
    );

    let mut tampered = signed();
    tampered.claims.roles.insert("lead".to_owned());
    refused(
        &vectors,
        "adding_a_role_breaks_the_signature",
        as_result(run(&tampered, NOW + 10, AUDIENCE, None)),
    );

    refused(
        &vectors,
        "another_audience_is_refused",
        as_result(run(&signed(), NOW + 10, "!other:example.test", None)),
    );
    refused(
        &vectors,
        "an_expired_command_is_refused",
        as_result(run(&signed(), NOW + 200, AUDIENCE, None)),
    );
    refused(
        &vectors,
        "a_future_command_is_refused",
        as_result(run(&signed(), NOW - 60, AUDIENCE, None)),
    );

    let mut elsewhere = claims();
    elsewhere.issuer = "@gateway:elsewhere.test".to_owned();
    refused(
        &vectors,
        "an_issuer_outside_the_realm_is_refused",
        as_result(run(&support::sign(&elsewhere), NOW + 10, AUDIENCE, None)),
    );

    let mut version = claims();
    version.version = 2;
    refused(
        &vectors,
        "an_unsupported_version_is_refused",
        as_result(run(&support::sign(&version), NOW + 10, AUDIENCE, None)),
    );

    let mut scope = claims();
    scope.scope = "another/v1".to_owned();
    refused(
        &vectors,
        "a_different_scope_is_refused",
        as_result(run(&support::sign(&scope), NOW + 10, AUDIENCE, None)),
    );

    let empty: BTreeMap<String, Value> = BTreeMap::new();
    let missing = Signed::from_content(&Value::object(empty), CONTENT_KEY).expect_err("a refusal");
    assert_eq!(
        missing.code(),
        recorded_reason(case(&vectors, "content_without_the_key_is_refused")).expect("a reason")
    );

    let mut public = claims();
    public.roles = ["public".to_owned()].into_iter().collect();
    public.command = "/story plan".to_owned();
    refused(
        &vectors,
        "a_public_caller_may_not_plan_a_story",
        as_result(run(&support::sign(&public), NOW + 10, AUDIENCE, None)),
    );

    let mut forged = signed();
    forged.signature = Signature::parse(&"0".repeat(64)).expect("hex");
    refused(
        &vectors,
        "a_forged_signature_is_refused",
        as_result(run(&forged, NOW + 10, AUDIENCE, None)),
    );

    let mut seen = BTreeSet::new();
    verified(
        &vectors,
        "the_first_use_of_a_nonce_verifies",
        run(&signed(), NOW + 10, AUDIENCE, Some(&mut seen)),
    );
    refused(
        &vectors,
        "the_same_nonce_twice_is_refused",
        as_result(run(&signed(), NOW + 10, AUDIENCE, Some(&mut seen))),
    );

    // --- boundaries -------------------------------------------------------
    verified(
        &vectors,
        "exactly_at_the_expiry_threshold_verifies",
        run(&signed(), NOW + 120 + 30, AUDIENCE, None),
    );
    refused(
        &vectors,
        "one_second_past_the_expiry_threshold_is_refused",
        as_result(run(&signed(), NOW + 120 + 31, AUDIENCE, None)),
    );
    verified(
        &vectors,
        "exactly_at_the_not_yet_valid_threshold_verifies",
        run(&signed(), NOW - 30, AUDIENCE, None),
    );
    refused(
        &vectors,
        "one_second_before_the_not_yet_valid_threshold_is_refused",
        as_result(run(&signed(), NOW - 31, AUDIENCE, None)),
    );

    let mut forged = signed();
    forged.signature = Signature::parse(&"0".repeat(64)).expect("hex");
    refused(
        &vectors,
        "an_expired_context_with_a_bad_signature_reports_expiry_first",
        as_result(run(&forged, NOW + 400, AUDIENCE, None)),
    );

    let mut extra = claims();
    extra.command = "/search find --all".to_owned();
    refused(
        &vectors,
        "a_command_with_extra_words_is_not_allowed",
        as_result(run(&support::sign(&extra), NOW + 10, AUDIENCE, None)),
    );

    let mut unsigned_tag = signed();
    unsigned_tag.signature = Signature::parse(&"0".repeat(64)).expect("hex");
    refused(
        &vectors,
        "an_empty_signature_is_refused",
        as_result(run(&unsigned_tag, NOW + 10, AUDIENCE, None)),
    );
}

#[test]
fn the_port_reproduces_the_reference_capability_arithmetic() {
    let vectors = vectors();
    let table = table();

    let cases: &[(&str, &[&str])] = &[
        ("the_lead_role_reaches_furthest", &["lead"]),
        (
            "unknown_roles_grant_nothing_beyond_the_default",
            &["nobody"],
        ),
        ("roles_union_rather_than_sum", &["tester", "lead"]),
        ("role_names_are_case_tolerant", &["LEAD"]),
        ("an_empty_role_list_gets_the_default", &[]),
        ("the_wildcard_role_allows_any_command", &["officers"]),
    ];

    for (name, roles) in cases {
        let case = case(&vectors, name);
        let expected = recorded_capabilities(case);
        let actual = capabilities_for(roles.iter().copied(), &table);
        assert_eq!(actual, expected, "{name}: capabilities differ");
        assert_eq!(
            command_allowed("/story plan", &actual),
            case["command_allowed"].as_bool().expect("a boolean"),
            "{name}: the command decision differs"
        );
    }
}

#[test]
fn the_port_reproduces_the_reference_canonical_bytes_and_tag() {
    let vectors = vectors();

    // The reference's serialisation fixture, in this crate's vocabulary.
    let mut claims = Claims::new(ISSUER, "agent-gateway", "user-1", AUDIENCE, "/search find")
        .with_display("tester")
        .with_roles(["tester"])
        .with_parameter("query", Value::Text("who is first".to_owned()))
        .with_parameter("limit", Value::Integer(3))
        .with_ids("txn-0001", "nonce-0000000000000001")
        .with_validity(NOW, 120);

    let entry = case(&vectors, "the_canonical_bytes_and_signature");
    let canonical = String::from_utf8(claims.canonical().expect("canonical bytes")).expect("utf-8");
    assert_eq!(
        canonical,
        entry["canonical"].as_str().expect("a canonical string")
    );
    assert!(canonical.contains(auth_context::DEFAULT_SCOPE));
    assert_eq!(
        signer()
            .sign(
                "agent-gateway",
                claims.canonical().expect("bytes").as_slice()
            )
            .expect("a tag")
            .as_str(),
        entry["signature"].as_str().expect("a signature")
    );

    // The optional field, absent.
    claims.subject_display = None;
    let without = case(&vectors, "the_canonical_bytes_without_an_optional_field");
    assert_eq!(
        String::from_utf8(claims.canonical().expect("canonical bytes")).expect("utf-8"),
        without["canonical"].as_str().expect("a canonical string")
    );

    // The signature is not inside the bytes it covers.
    let equal = case(&vectors, "the_signature_is_excluded_from_the_signed_bytes");
    assert_eq!(equal["equal"].as_bool(), Some(true));

    let signed = claims.sign(&signer()).expect("a signed context");
    let with_tag = signed.to_value();
    let reparsed = Signed::from_value(&with_tag).expect("a parsed context");
    assert_eq!(
        reparsed.canonical().expect("canonical bytes"),
        signed.canonical().expect("canonical bytes")
    );
}

#[test]
fn the_vector_file_covers_every_case_the_oracle_runs() {
    let vectors = vectors();
    let cases = vectors["cases"].as_array().expect("a case list");
    assert_eq!(cases.len(), 31, "the oracle's case count moved");
    assert_eq!(vectors["case_count"].as_u64(), Some(31));
    for required in [
        "a_signed_command_verifies_and_names_the_human",
        "exactly_at_the_expiry_threshold_verifies",
        "the_canonical_bytes_and_signature",
        "the_wildcard_role_allows_any_command",
    ] {
        assert!(
            cases.iter().any(|case| case["case"] == json!(required)),
            "{required} is missing"
        );
    }
}

#[test]
fn the_principal_is_the_actor_never_the_issuer() {
    // The reference's `principal` was `discord:<user id>`. The scheme is the deployment's, and the value is the
    // subject: a command is attributed to the human who asked, not to the gateway that signed it.
    let table = table();
    let verified = verify(&signed(), &signer(), &policy(&table), None).expect("a verified context");
    assert_eq!(verified.principal("platform"), "platform:user-1");
    assert_ne!(verified.principal("platform"), ISSUER);

    // And the table is data: a deployment that grants nothing refuses every command.
    let empty = CapabilityTable::new();
    assert!(verify(&signed(), &signer(), &policy(&empty), None).is_err());
}
