//! The signature vectors, pinned.
//!
//! Every triple here was produced by the reference implementation with Ed25519: the key seeds are the
//! bytes 1..=32, 33..=64 and 65..=96, and the signatures were checked against the signed bytes shown
//! before they were recorded. The verifier in `support` answers `true` only for an exact triple, so
//! these tests fail if this crate builds different bytes, decodes a key or a signature differently,
//! or picks a key the reference would not.
//!
//! The non-ASCII case is the reason this crate cannot use `canonical-json`: the reference escapes a
//! non-ASCII character to `\uXXXX`, while UTF-8 would write the character itself, and the bytes would
//! no longer be the bytes the signature covers.

mod support;

use delegated_commission::{
    Claim, ClaimVerifier, ConfigError, KeyRing, PublicKey, SignatureScheme, base64,
};
use support::{
    KEY_1, KEY_2, KEY_3, Oracle, SIG_1, SIG_2, SIG_3, SIG_ASTRAL, SIG_NONASCII, SIGNED_ASTRAL,
    SIGNED_C001, SIGNED_NONASCII, claim, ring,
};

fn checker<'a>(
    ring: &'a KeyRing,
    scheme: &'a SignatureScheme,
    oracle: &'a Oracle,
) -> ClaimVerifier<'a> {
    ClaimVerifier::new(ring, scheme, oracle)
}

#[test]
fn public_keys_decode_to_the_reference_material() {
    let key = PublicKey::from_base64(KEY_1).expect("key 1");
    assert_eq!(key.as_bytes().len(), 32);
    assert_eq!(base64::encode(key.as_bytes()), KEY_1);
    assert_eq!(
        PublicKey::from_base64(KEY_2)
            .expect("key 2")
            .as_bytes()
            .len(),
        32
    );
    assert_eq!(
        PublicKey::from_base64(KEY_3)
            .expect("key 3")
            .as_bytes()
            .len(),
        32
    );
    let ring = ring();
    assert_eq!(ring.len(), 2);
    assert_eq!(
        ring.keys().first().map(PublicKey::as_bytes),
        Some(key.as_bytes())
    );
}

#[test]
fn the_reference_signed_bytes_are_reproduced() {
    assert_eq!(claim().signed_bytes(), SIGNED_C001);
    assert_eq!(claim().signed_bytes().len(), 101);
}

#[test]
fn a_claim_signed_by_either_key_verifies_during_a_rotation() {
    let oracle = Oracle::reference();
    let ring = ring();
    let scheme = SignatureScheme::raw();
    let check = checker(&ring, &scheme, &oracle);
    assert!(check.verify(&claim(), SIG_1));
    assert!(check.verify(&claim(), SIG_2));
    // The same claim under a ring that no longer holds key 2 does not verify.
    let old = KeyRing::new([KEY_1]).expect("one key");
    assert!(!checker(&old, &scheme, &oracle).verify(&claim(), SIG_2));
}

#[test]
fn a_signature_by_a_key_outside_the_ring_does_not_verify() {
    let oracle = Oracle::reference();
    let ring = ring();
    let scheme = SignatureScheme::raw();
    let checker = checker(&ring, &scheme, &oracle);
    // Key 3 signed these bytes, but only keys 1 and 2 are honoured.
    assert!(!checker.verify(&claim(), SIG_3));
}

#[test]
fn a_signature_is_independent_of_the_token_key_order() {
    // The token spells the same claim with its keys in a different order; the signed bytes are
    // sorted, so the same signature still covers it.
    let token = r#"{"on_behalf_of":"person-p","uid":"c-001","actions":["publish_card","write_review"],"actor":"agent-a"}"#;
    let reordered = claim_from_token(token);
    assert_eq!(reordered, claim());
    assert_eq!(reordered.signed_bytes(), SIGNED_C001);
    let oracle = Oracle::reference();
    let ring = ring();
    let scheme = SignatureScheme::raw();
    assert!(checker(&ring, &scheme, &oracle).verify(&reordered, SIG_1));
}

#[test]
fn a_non_ascii_claim_is_signed_as_escaped_ascii() {
    let token = r#"{"uid":"c-002","actor":"ag\u00e9nt","on_behalf_of":"p"}"#;
    let claim = claim_from_token(token);
    assert_eq!(claim.actor, "ag\u{e9}nt");
    assert_eq!(claim.signed_bytes(), SIGNED_NONASCII);
    // Fifty-five bytes: the six-character escape, not the two UTF-8 bytes of the character.
    assert_eq!(claim.signed_bytes().len(), 55);
    assert!(claim.signed_bytes().is_ascii());
    assert!(claim.signed_bytes().contains("\\u00e9"));
    let oracle = Oracle::reference();
    let ring = ring();
    let scheme = SignatureScheme::raw();
    assert!(checker(&ring, &scheme, &oracle).verify(&claim, SIG_NONASCII));
}

#[test]
fn a_character_outside_the_basic_plane_is_a_surrogate_pair() {
    let token = r#"{"uid":"c-003","actor":"a\ud83d\ude00b","on_behalf_of":"p"}"#;
    let claim = claim_from_token(token);
    assert_eq!(claim.actor, "a\u{1f600}b");
    assert_eq!(claim.signed_bytes(), SIGNED_ASTRAL);
    assert!(claim.signed_bytes().contains("\\ud83d\\ude00"));
    let oracle = Oracle::reference();
    let ring = ring();
    let scheme = SignatureScheme::raw();
    assert!(checker(&ring, &scheme, &oracle).verify(&claim, SIG_ASTRAL));
}

#[test]
fn the_scheme_prefix_is_configuration() {
    let oracle = Oracle::reference();
    let ring = ring();
    let raw = SignatureScheme::raw();
    let prefixed = SignatureScheme::prefixed("test-scheme:v1:").expect("a prefix");
    // The configured prefix is required: absent is not accepted, and present must be exact.
    assert!(!checker(&ring, &prefixed, &oracle).verify(&claim(), SIG_1));
    assert!(checker(&ring, &raw, &oracle).verify(&claim(), SIG_1));
    let carried = format!("test-scheme:v1:{SIG_1}");
    assert!(checker(&ring, &prefixed, &oracle).verify(&claim(), &carried));
    // A different prefix is a different scheme.
    let other = SignatureScheme::prefixed("another:v1:").expect("a prefix");
    assert!(!checker(&ring, &other, &oracle).verify(&claim(), &carried));
    // A raw scheme does not strip anything, so the prefixed form is not base64.
    assert!(!checker(&ring, &raw, &oracle).verify(&claim(), &carried));
}

#[test]
fn a_signature_that_is_not_base64_is_not_a_signature() {
    let oracle = Oracle::reference();
    let ring = ring();
    let scheme = SignatureScheme::raw();
    let checker = checker(&ring, &scheme, &oracle);
    assert!(!checker.verify(&claim(), ""));
    assert!(!checker.verify(&claim(), "not base64!"));
    assert!(!checker.verify(&claim(), "aGk="));
    assert!(!checker.verify(&claim(), &SIG_1.replace('k', "!")));
}

#[test]
fn no_configured_keys_verifies_nothing() {
    let oracle = Oracle::reference();
    let empty = KeyRing::empty();
    let scheme = SignatureScheme::raw();
    let checker = checker(&empty, &scheme, &oracle);
    assert!(!checker.verify(&claim(), SIG_1));
    assert!(!checker.verify(&claim(), SIG_2));
}

#[test]
fn a_configured_key_that_is_wrong_is_a_configuration_error() {
    assert_eq!(
        KeyRing::new(["not base64!"]).unwrap_err(),
        ConfigError::KeyEncoding
    );
    assert_eq!(KeyRing::new([""]).unwrap_err(), ConfigError::KeyEncoding);
    // 16 bytes, valid base64, wrong length.
    let short = base64::encode(&[0_u8; 16]);
    assert_eq!(
        KeyRing::new([short]).unwrap_err(),
        ConfigError::KeyLength { bytes: 16 }
    );
    // One bad entry refuses the whole key set; it is never skipped.
    let mut keys = vec![KEY_1.to_owned(), "bad key".to_owned()];
    assert_eq!(KeyRing::new(&keys).unwrap_err(), ConfigError::KeyEncoding);
    keys.pop();
    assert_eq!(KeyRing::new(&keys).expect("one good key").len(), 1);
    assert_eq!(
        SignatureScheme::prefixed("").unwrap_err(),
        ConfigError::SignaturePrefixEmpty
    );
}

/// Read a claim from a token the way an adapter does.
fn claim_from_token(token: &str) -> Claim {
    let value: serde_json::Value = serde_json::from_str(token).expect("the token is JSON");
    let actions = value
        .get("actions")
        .and_then(serde_json::Value::as_array)
        .map(|actions| {
            actions
                .iter()
                .map(|action| action.as_str().expect("an act name").to_owned())
                .collect::<Vec<_>>()
        });
    let mut claim = Claim::new(
        value
            .get("uid")
            .and_then(serde_json::Value::as_str)
            .expect("a uid"),
        value
            .get("actor")
            .and_then(serde_json::Value::as_str)
            .expect("an actor"),
        value
            .get("on_behalf_of")
            .and_then(serde_json::Value::as_str)
            .expect("a grantor"),
    );
    if let Some(actions) = actions {
        claim = claim.with_actions(actions);
    }
    claim
}
