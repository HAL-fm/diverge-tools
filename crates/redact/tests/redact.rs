//! Redaction tests: the reference's four, then the gaps the extraction plan names.
//!
//! Every fixture here is inert. The AWS key is the documented example key, the literals are invented,
//! and no fixture carries an estate identifier.

use redact::{Catalog, ContainerPolicy, MaskStyle, Redactor, Value, scrub_buffers};
use serde_json::json;

fn engine() -> Redactor {
    Redactor::defaults().expect("the bundled catalog compiles")
}

// --- ported from tests/test_redactor.py -------------------------------------

#[test]
fn test_aws_key_redacted() {
    // ported: tests/test_redactor.py::test_aws_key_redacted
    let result = engine().redact_text("creds: AKIAIOSFODNN7EXAMPLE");
    assert!(result.was_redacted());
    assert!(
        !result
            .text()
            .expect("text")
            .contains("AKIAIOSFODNN7EXAMPLE")
    );
    assert_eq!(result.redacted, vec!["aws_access_key"]);
}

#[test]
fn test_nested_dict_scrub() {
    // ported: tests/test_redactor.py::test_nested_dict_scrub
    let payload = json!({"user": {"email": "a@b.co", "token": "sk-live-999"}});
    let result = engine().redact(&payload);
    let dumped = serde_json::to_string(&result.data).expect("serialises");
    assert!(!dumped.contains("sk-live-999"), "{dumped}");
    assert!(!dumped.contains("a@b.co"), "{dumped}");
}

#[test]
fn test_literal_rotation_scrub() {
    // ported: tests/test_redactor.py::test_literal_rotation_scrub
    let mut engine = Redactor::defaults().expect("catalog");
    engine.register_literal("super-secret-key", "sk");
    assert!(engine.redact_text("x super-secret-key y").was_redacted());
    engine.scrub_literals();
    assert!(!engine.redact_text("x super-secret-key y").was_redacted());
}

#[test]
fn test_memory_scrubber_overwrites_buffers() {
    // ported: tests/test_redactor.py::test_memory_scrubber_overwrites_bytearray
    let mut buffers = vec![b"secret-value".to_vec()];
    assert_eq!(scrub_buffers(&mut buffers), 1);
    assert_eq!(buffers[0], vec![0u8; "secret-value".len()]);
}

#[test]
fn redacting_in_place_replaces_the_buffer_it_was_given() {
    // The Rust spelling of "scrub on rotation": the caller's buffer is the plaintext's home, so the
    // engine takes it, wipes it, and writes the redacted form back.
    // Fixture, not a credential: redacting a key-shaped string is the behaviour under test.
    let mut buffer = String::from("token=aaaaaaaaaaaa");
    let result = engine().redact_text_in_place(&mut buffer);
    assert!(result.was_redacted());
    assert!(!buffer.contains("aaaaaaaaaaaa"), "{buffer}");
    assert!(buffer.contains("[REDACTED:"), "{buffer}");
}

// --- gap 1: phone numbers ---------------------------------------------------

#[test]
fn a_phone_number_is_masked_including_its_leading_plus() {
    let engine = engine();
    for number in [
        "+1 (555) 010-0199",
        "+44 20 7946 0958",
        "555-010-0199",
        "(555) 010-0199",
    ] {
        let text = format!("callback {number} please");
        let result = engine.redact_text(&text);
        let out = result.text().expect("text");
        assert!(result.was_redacted(), "{number} was not redacted: {out}");
        assert!(!out.contains("555"), "{number} leaked a fragment: {out}");
    }
}

#[test]
fn things_that_only_look_like_phone_numbers_are_left_alone() {
    // The reference masked all of these: a build number, a version, a date, a dotted quad.
    let engine = engine();
    for text in [
        "build 12345678901",
        "version 1.2.3.4.5",
        "released 2026-01-02",
        "released 02/01/2026",
        "count 1234567",
    ] {
        let result = engine.redact_text(text);
        assert!(
            !result.redacted.iter().any(|name| name == "phone"),
            "{text} was treated as a phone number: {result:?}"
        );
    }
}

#[test]
fn an_ipv4_address_is_not_reported_as_a_phone_number() {
    let result = engine().redact_text("host 10.0.0.7");
    assert_eq!(result.redacted, vec!["ipv4"], "{result:?}");
    assert_eq!(result.text().expect("text"), "host [REDACTED:ipv4]");
}

// --- gap 2: IPv6 ------------------------------------------------------------

#[test]
fn an_ipv6_address_is_masked() {
    // Exact output, not "the address is absent": a pattern that matches a prefix of the address
    // leaves a fragment behind, and an absence assertion on the full address still passes.
    let engine = engine();
    for address in [
        "::1",
        "2001:db8::1",
        "fe80::1",
        "fe80::",
        "fe80::1ff:fe23:4567:890a",
        "2001:0db8:85a3:0000:0000:8a2e:0370:7334",
        "::ffff:192.0.2.128",
    ] {
        let result = engine.redact_text(&format!("peer {address} up"));
        assert_eq!(
            result.text().expect("text"),
            "peer [REDACTED:ipv6] up",
            "{address} did not mask to one span"
        );
    }
}

#[test]
fn a_clock_time_or_mac_address_is_not_an_ipv6_address() {
    let engine = engine();
    for text in ["started 12:30:45", "nic 00:1a:2b:3c:4d:5e"] {
        let result = engine.redact_text(text);
        assert!(
            !result.redacted.iter().any(|name| name == "ipv6"),
            "{text} was treated as an IPv6 address: {result:?}"
        );
    }
}

// --- gap 3: quoted secrets --------------------------------------------------

#[test]
fn a_quoted_secret_in_free_text_is_masked() {
    // The reference could only see this inside a dictionary, by key name.
    let engine = engine();
    for text in [
        r#"password="hunter2-trombone""#,
        "password: 'hunter2-trombone'",
        "secret=hunter2trombone",
        "api_key=aaaaaaaaaaaaaaaa",
    ] {
        let result = engine.redact_text(text);
        assert!(result.was_redacted(), "{text} was not redacted");
        assert!(
            !result.text().expect("text").contains("hunter2trombone"),
            "{text} leaked: {:?}",
            result.text()
        );
    }
}

// --- gap 4: emails ----------------------------------------------------------

#[test]
fn email_addresses_are_masked() {
    let engine = engine();
    for address in [
        "a@b.co",
        "user.name+tag@example.co.uk",
        "ops_team@example.org",
    ] {
        let result = engine.redact_text(&format!("mail {address} now"));
        assert_eq!(result.redacted, vec!["email"], "{address}: {result:?}");
        assert!(!result.text().expect("text").contains(address));
    }
}

// --- gap 5: nested traversal ------------------------------------------------

#[test]
fn a_sensitive_key_holding_a_container_is_masked() {
    // The reference recursed into a container under a sensitive key and passed it straight through.
    let payload = json!({"token": ["a"], "authorization": {"scheme": "Bearer", "value": "x"}});
    let result = engine().redact(&payload);
    let dumped = serde_json::to_string(&result.data).expect("serialises");
    // Key order follows the payload: `preserve_order` is on so a catalog's pattern order survives,
    // and redaction must not rewrite a document's shape either.
    assert_eq!(
        dumped,
        r#"{"token":"[REDACTED:token]","authorization":"[REDACTED:authorization]"}"#
    );
    assert_eq!(result.redacted, vec!["key:token", "key:authorization"]);
}

#[test]
fn the_reference_behaviour_is_available_when_structure_is_the_point() {
    let mut catalog = Catalog::defaults();
    catalog.containers = ContainerPolicy::Recurse;
    let engine = Redactor::new(catalog).expect("compiles");
    let payload = json!({"tokens": ["plain", "AKIAIOSFODNN7EXAMPLE"]});
    let result = engine.redact(&payload);
    let out = result.data["tokens"].as_array().expect("array");
    assert_eq!(out[0], json!("plain"));
    assert_eq!(out[1], json!("[REDACTED:aws_access_key]"));
}

#[test]
fn traversal_reaches_arrays_of_objects_and_objects_of_arrays() {
    let payload = json!({
        "events": [
            {"actor": {"email": "a@b.co"}},
            {"headers": {"authorization": "Bearer abcdefghijklmnopqrstuvwxyz"}},
        ],
        "matrix": [["555-010-0199"]]
    });
    let result = engine().redact(&payload);
    let dumped = serde_json::to_string(&result.data).expect("serialises");
    assert!(!dumped.contains("a@b.co"), "{dumped}");
    assert!(!dumped.contains("abcdefghijklmnopqrstuvwxyz"), "{dumped}");
    assert!(!dumped.contains("555-010-0199"), "{dumped}");
}

#[test]
fn a_value_that_is_not_a_string_is_left_alone() {
    let payload = json!({"count": 3, "ok": true, "nothing": null});
    let result = engine().redact(&payload);
    assert_eq!(result.data, payload);
    assert!(!result.was_redacted());
}

#[test]
fn a_blank_value_under_a_sensitive_key_is_not_masked() {
    // The reference skips null and the empty string; masking them would add noise, not safety.
    let payload = json!({"token": "", "secret": null});
    let result = engine().redact(&payload);
    assert_eq!(result.data, payload);
    assert!(!result.was_redacted());
}

// --- mask styles ------------------------------------------------------------

#[test]
fn the_hash_style_is_stable_and_short() {
    let mut catalog = Catalog::defaults();
    catalog.mask_style = MaskStyle::Hash;
    let engine = Redactor::new(catalog).expect("compiles");
    let first = engine.redact_text("AKIAIOSFODNN7EXAMPLE");
    let second = engine.redact_text("AKIAIOSFODNN7EXAMPLE");
    let out = first.text().expect("text");
    assert_eq!(out, second.text().expect("text"));
    assert!(out.starts_with("[HASH:aws_access_key:"), "{out}");
    assert_eq!(out.len(), "[HASH:aws_access_key:".len() + 12 + 1);
}

#[test]
fn the_partial_style_keeps_two_characters_at_each_end() {
    let mut catalog = Catalog::defaults();
    catalog.mask_style = MaskStyle::Partial;
    let engine = Redactor::new(catalog).expect("compiles");
    assert_eq!(
        engine
            .redact_text("AKIAIOSFODNN7EXAMPLE")
            .text()
            .expect("text"),
        "AK...LE"
    );
}

#[test]
fn a_literal_uses_the_full_mask_whatever_the_style() {
    // The reference does this too: a fragment of a whole secret is not a redaction.
    let mut catalog = Catalog::defaults();
    catalog.mask_style = MaskStyle::Hash;
    let mut engine = Redactor::new(catalog).expect("compiles");
    engine.register_literal("rotate-me-0123456789", "rotated");
    let out = engine.redact_text("value rotate-me-0123456789 here");
    assert_eq!(out.text().expect("text"), "value [REDACTED:rotated] here");
}

// --- catalog ----------------------------------------------------------------

#[test]
fn the_bundled_catalog_compiles_and_carries_the_reference_patterns() {
    let catalog = Catalog::from_json(redact::DEFAULT_CATALOG).expect("parses");
    for name in [
        "aws_access_key",
        "aws_secret",
        "jwt",
        "bearer_token",
        "api_key",
        "private_key",
        "credit_card",
        "ssn",
        "email",
        "phone",
        "ipv4",
        "url_creds",
    ] {
        assert!(
            catalog
                .patterns
                .iter()
                .any(|(candidate, _)| candidate == name),
            "missing reference pattern {name}"
        );
    }
    assert!(catalog.patterns.iter().any(|(name, _)| name == "ipv6"));
    assert!(catalog.sensitive_keys.contains("authorization"));
    assert_eq!(catalog.sensitive_keys.len(), 15);
}

#[test]
fn a_catalog_that_cannot_be_read_is_refused_rather_than_defaulted() {
    for bad in [
        r#"{"mask_style":"shouty","patterns":{}}"#,
        r#"{"sensitive_key_containers":"explode","patterns":{}}"#,
        r#"{"patterns":{"x":{"nope":1}}}"#,
        r#"[]"#,
        r#"{"patterns":{"broken":"(unclosed"}}"#,
    ] {
        let result = Catalog::from_json(bad).and_then(Redactor::new);
        assert!(result.is_err(), "accepted a bad catalog: {bad}");
    }
}

#[test]
fn an_unknown_pattern_name_is_accepted_as_it_matches() {
    // Validation is per known kind; an operator's own pattern is theirs to get right.
    let mut engine = Redactor::defaults().expect("catalog");
    engine
        .register_pattern("employee_id", r"EMP-[0-9]{6}")
        .expect("compiles");
    let result = engine.redact_text("held by EMP-123456 today");
    assert_eq!(result.redacted, vec!["employee_id"]);
    assert_eq!(
        result.text().expect("text"),
        "held by [REDACTED:employee_id] today"
    );
}

#[test]
fn categories_are_counted_for_an_audit_line_and_never_carry_values() {
    let payload: Value = json!({"a": "a@b.co", "b": "c@d.co", "token": "sk-live-999"});
    let result = engine().redact(&payload);
    let counts = result.counts();
    assert_eq!(counts.get("email"), Some(&2));
    assert_eq!(counts.get("key:token"), Some(&1));
    let rendered = format!("{counts:?}");
    assert!(!rendered.contains("sk-live-999"), "{rendered}");
    assert!(!rendered.contains("a@b.co"), "{rendered}");
}

#[test]
fn a_refused_candidate_does_not_hide_a_phone_number_beside_it() {
    // The scan used to jump past a refused candidate, so a real number sharing its line was never
    // looked at. Both of these were unmasked before the fix.
    let engine = engine();
    for text in [
        "ids 1234567 555-010-0199 end",
        "build 2026-01-02 555-010-0199",
    ] {
        let result = engine.redact_text(text);
        let out = result.text().expect("text");
        assert!(
            result.redacted.iter().any(|name| name == "phone"),
            "{text}: {out}"
        );
        assert!(out.contains("[REDACTED:phone]"), "{text}: {out}");
        assert!(!out.contains("010-0199"), "{text} leaked the number: {out}");
    }
}

#[test]
fn dotted_phone_numbers_are_masked_and_dotted_addresses_are_not_phones() {
    let engine = engine();
    for number in ["555.010.0199", "+1.555.010.0199"] {
        let result = engine.redact_text(&format!("call {number} today"));
        assert!(
            result.redacted.iter().any(|name| name == "phone"),
            "{number} was not masked: {result:?}"
        );
        assert!(
            !result.text().expect("text").contains("0199"),
            "{number} leaked"
        );
    }
    // An address is masked as an address, and a version is masked as neither.
    assert_eq!(engine.redact_text("host 10.0.0.7").redacted, vec!["ipv4"]);
    // A dotted version is not a phone. The address pattern still takes the first four groups, which
    // is the reference's own over-match and is recorded as such; what must not happen is phone.
    assert!(
        !engine
            .redact_text("version 1.2.3.4.5")
            .redacted
            .iter()
            .any(|n| n == "phone")
    );
}

#[test]
fn a_lowercase_secret_is_the_same_secret() {
    // The reference compiles with re.IGNORECASE; a pattern that only matched uppercase would leave a
    // lowercased log line in the clear.
    let engine = engine();
    let result = engine.redact_text("creds: akiaiosfodnn7example");
    assert_eq!(result.redacted, vec!["aws_access_key"], "{result:?}");
    let pem = engine.redact_text("-----begin rsa private key-----");
    assert_eq!(pem.redacted, vec!["private_key"], "{pem:?}");
    assert!(!pem.text().expect("text").contains("private key"));
}

#[test]
fn a_timestamp_is_not_turned_into_a_phone_number() {
    // Pattern order matters: with the catalog's order scrambled, `phone` could run before the date
    // checks and turn `2026-01-02 10:00` into a mask with `:00` left over.
    let engine = engine();
    for text in ["stamped 2026-01-02 10:00", "at 2026-01-02T10:00:00Z"] {
        let result = engine.redact_text(text);
        assert!(
            !result.text().expect("text").contains("[REDACTED:phone]"),
            "{text}: {result:?}"
        );
        assert!(
            result.text().expect("text").contains("2026-01-02"),
            "{text}: {result:?}"
        );
    }
}

#[test]
fn a_json_log_line_with_a_quoted_key_is_masked() {
    let result = engine().redact_text(r#"{"level":"info","password": "hunter2trombone"}"#);
    let out = result.text().expect("text");
    assert!(result.was_redacted(), "{out}");
    assert!(!out.contains("hunter2trombone"), "{out}");
}

#[test]
fn a_catalog_with_the_wrong_types_is_refused_rather_than_defaulted() {
    // Every one of these used to be silently dropped, which turned redaction off while looking on.
    for bad in [
        r#"{"patterns": []}"#,
        r#"{"patterns": "AKIA[0-9A-Z]{16}"}"#,
        r#"{"patterns": {"x": 5}}"#,
        r#"{"patterns": {"x": {"regex": 5}}}"#,
        r#"{"sensitive_keys": "token"}"#,
        r#"{"sensitive_keys": [1]}"#,
        r#"{"sensitive_keys": {"token": true}}"#,
        r#"{"literals": "abc"}"#,
        r#"{"literals": [1, 2]}"#,
        r#"{"mask_style": 7}"#,
        r#"{"sensitive_key_containers": []}"#,
    ] {
        assert!(
            Catalog::from_json(bad).is_err(),
            "accepted a malformed catalog: {bad}"
        );
    }
}

// --- re-review regressions ---------------------------------------------------

#[test]
fn a_parenthesised_number_is_masked_whole() {
    // Every one of these used to leave a fragment: `+1 `, `(555)`, `+44 (0)`, `+49 ` and a trailing
    // `6`. Asserting the whole line is what catches a partial mask; `contains` does not.
    let engine = engine();
    for (text, expected) in [
        ("+1 (555) 010-0199", "[REDACTED:phone]"),
        ("(555)010-0199", "[REDACTED:phone]"),
        ("+44 (0)20 7946 0958", "[REDACTED:phone]"),
        ("+49 (0) 30 123456", "[REDACTED:phone]"),
        ("555 - 010 - 0199", "[REDACTED:phone]"),
        ("+1.555.010.0199", "[REDACTED:phone]"),
    ] {
        let result = engine.redact_text(&format!("call {text} now"));
        assert_eq!(
            result.text().expect("text"),
            format!("call {expected} now"),
            "{text}"
        );
    }
}

#[test]
fn a_spaced_card_number_is_masked_whole_and_leaves_no_digits() {
    // The failure mode was a mask *beside* live digits: `[REDACTED:phone]3 10005`. A card number is
    // now matched as one span before the phone scanner sees it, and the Luhn check is what makes a
    // 13–19 digit run a card rather than an id.
    let engine = engine();
    for number in [
        "3782 822463 10005",   // Amex test number
        "3056 930902 5904",    // Diners test number
        "4111 1111 1111 1111", // Visa test number, spaced
        "4111-1111-1111-1111", // Visa test number, hyphenated
        "4012 8888 8888 1881", // a published test card, Luhn-valid
    ] {
        let result = engine.redact_text(&format!("card {number} ok"));
        assert_eq!(
            result.text().expect("text"),
            "card [REDACTED:card_number] ok",
            "{number}: {result:?}"
        );
        assert_eq!(result.redacted, vec!["card_number"], "{number}");
    }
}

#[test]
fn a_digit_run_that_is_not_a_card_is_not_masked_in_pieces() {
    // 16 digits that fail Luhn: nothing is masked, and nothing is masked *partially* either — no
    // digits beside a mask is the rule.
    let result = engine().redact_text("id 1234 5678 9012 3456 end");
    assert_eq!(result.text().expect("text"), "id 1234 5678 9012 3456 end");
    assert!(!result.was_redacted(), "{result:?}");
}

#[test]
fn a_long_run_of_colons_does_not_become_quadratic() {
    // The ipv6 candidate is a bounded run and a refused one is skipped whole; resuming one byte at a
    // time made this quadratic. The assertion is on *scaling*, not on milliseconds: this test also
    // runs under qemu, where a wall-clock bound would measure the emulator.
    let engine = engine();
    let time = |length: usize| -> f64 {
        let text = ":".repeat(length);
        let started = std::time::Instant::now();
        let result = engine.redact_text(&text);
        let seconds = started.elapsed().as_secs_f64();
        assert_eq!(
            result.text().expect("text"),
            text,
            "a run of colons is not an address"
        );
        assert!(!result.was_redacted());
        seconds
    };
    let small = time(5_000).max(0.002);
    let large = time(50_000);
    // Ten times the input must not cost a hundred times the work.
    assert!(large < small * 25.0, "5k took {small}s, 50k took {large}s");
}

#[test]
fn an_empty_literal_is_ignored_on_load() {
    // An empty literal matches every position in every string; `register_literal` ignores one, and
    // so does the loader.
    let catalog = Catalog::from_json(r#"{"literals": ["", "rotate-me-0123456789"]}"#)
        .expect("a catalog with an empty literal loads");
    assert_eq!(catalog.literals, vec!["rotate-me-0123456789"]);
    let engine = Redactor::new(catalog).expect("compiles");
    assert_eq!(
        engine.redact_text("plain prose").text().expect("text"),
        "plain prose"
    );
}

#[test]
fn a_catalog_with_a_typo_in_a_field_name_is_refused() {
    // `sensitive_key` instead of `sensitive_keys` would otherwise load and disable the key-name
    // signal while looking healthy.
    for bad in [
        r#"{"sensitive_key": ["token"]}"#,
        r#"{"masks": "full"}"#,
        r#"{"patterns": null}"#,
        r#"{"sensitive_keys": null}"#,
        r#"{"literals": null}"#,
        r#"{"mask_style": null}"#,
    ] {
        let error = Catalog::from_json(bad)
            .err()
            .unwrap_or_else(|| panic!("accepted {bad}"));
        assert!(!error.to_string().is_empty());
    }
}

// --- the third review round ------------------------------------------------

#[test]
fn a_space_separated_number_is_masked_without_a_plus_or_a_parenthesis() {
    // The scanner used to require a `+` or a parenthesis before it would treat a space as a group
    // separator, so an ordinary national number written with spaces was untouched.
    let engine = engine();
    for (text, expected) in [
        ("call 555 010 0199 now", "call [REDACTED:phone] now"),
        ("call 020 7946 0958 now", "call [REDACTED:phone] now"),
        ("call 555 0100 now", "call [REDACTED:phone] now"),
        ("ssn 123 45 6789", "ssn [REDACTED:phone]"),
    ] {
        assert_eq!(
            engine.redact_text(text).text().expect("text"),
            expected,
            "{text}"
        );
    }
}

#[test]
fn a_long_digit_run_beside_a_number_is_still_not_part_of_it() {
    // The two cases the space rule must not swallow: the id and the date stay intact, and the number
    // beside them is still masked.
    let engine = engine();
    assert_eq!(
        engine
            .redact_text("ids 1234567 555-010-0199 end")
            .text()
            .expect("text"),
        "ids 1234567 [REDACTED:phone] end"
    );
    assert_eq!(
        engine
            .redact_text("build 2026-01-02 555-010-0199")
            .text()
            .expect("text"),
        "build 2026-01-02 [REDACTED:phone]"
    );
}

#[test]
fn two_adjacent_parenthesised_numbers_do_not_merge() {
    // A second parenthesis may not open once the candidate is already a complete number; otherwise
    // the pair exceeded the digit bound and was refused as one span, leaking both.
    let engine = engine();
    for text in [
        "(555) 010-0199 (555) 010-0100",
        "(555)010-0199 (555)010-0100",
    ] {
        assert_eq!(
            engine.redact_text(text).text().expect("text"),
            "[REDACTED:phone] [REDACTED:phone]",
            "{text}"
        );
    }
}

#[test]
fn an_unclosed_parenthesis_does_not_leave_the_area_code_in_the_clear() {
    // The `(` sits inside the masked span, which is the point: a typo in a log line is not a reason
    // to print an area code.
    let result = engine().redact_text("unclosed (555 010-0199");
    let text = result.text().expect("text");
    assert_eq!(text, "unclosed [REDACTED:phone]");
}

#[test]
fn an_address_after_stray_colons_is_still_an_address() {
    // A refused colon run used to be skipped whole, which jumped over the address inside it.
    let engine = engine();
    for (text, expected) in [
        ("addr :2001:db8::1 up", "addr :[REDACTED:ipv6] up"),
        ("addr :::1 up", "addr :[REDACTED:ipv6] up"),
        // The stray colons stay: they are punctuation, not address. The address itself is masked.
        ("addr ::::2001:db8::1 up", "addr ::::[REDACTED:ipv6] up"),
    ] {
        assert_eq!(
            engine.redact_text(text).text().expect("text"),
            expected,
            "{text}"
        );
    }
}

#[test]
fn a_run_of_empty_parenthesised_groups_does_not_become_quadratic() {
    // Every rejected start used to rescan to the end of the input. The scan is bounded per candidate
    // and a refused run is skipped whole, so this is linear in the input.
    let engine = engine();
    let time = |repetitions: usize| -> f64 {
        let text = "(1) ".repeat(repetitions);
        let started = std::time::Instant::now();
        let _ = engine.redact_text(&text);
        started.elapsed().as_secs_f64()
    };
    let small = time(5_000).max(0.002);
    let large = time(50_000);
    assert!(
        large < small * 25.0,
        "20k chars took {small}s, 200k took {large}s"
    );
}

// --- the fourth review round -----------------------------------------------

#[test]
fn two_numbers_on_one_line_are_two_masks() {
    // A hyphen-formatted number no longer continues across a space, so the pair is not one >15-digit
    // span that gets refused and skipped.
    let engine = engine();
    assert_eq!(
        engine
            .redact_text("555-010-0199 555-010-0100")
            .text()
            .expect("text"),
        "[REDACTED:phone] [REDACTED:phone]"
    );
}

#[test]
fn a_date_beside_a_number_is_left_alone_and_the_number_is_masked() {
    // Dotted and dashed dates are refused by shape — three numeric groups with a four-digit year at
    // one end — and the scan then finds the number after them.
    let engine = engine();
    for (text, expected) in [
        ("25.12.2026 555-010-0199", "25.12.2026 [REDACTED:phone]"),
        ("12-25-2026 555-010-0199", "12-25-2026 [REDACTED:phone]"),
        ("2026-01-02 555-010-0199", "2026-01-02 [REDACTED:phone]"),
    ] {
        assert_eq!(
            engine.redact_text(text).text().expect("text"),
            expected,
            "{text}"
        );
    }
}

#[test]
fn an_identifier_before_a_number_is_left_whole_and_the_number_is_masked() {
    // The run is over fifteen digits, so it is not one number; it holds a hyphen-formatted token,
    // which is, so the scan resumes there. The identifier in front is not masked in pieces.
    let engine = engine();
    assert_eq!(
        engine
            .redact_text("1234 5678 9012 3456 555-010-0199")
            .text()
            .expect("text"),
        "1234 5678 9012 3456 [REDACTED:phone]"
    );
    assert_eq!(
        engine
            .redact_text("id 1234 5678 9012 3456 end")
            .text()
            .expect("text"),
        "id 1234 5678 9012 3456 end"
    );
}

#[test]
fn punctuation_before_a_number_does_not_stop_it_being_masked() {
    // A hyphen or dot is part of a number only between digits; after a word or a bracket it is
    // punctuation, and the number beside it still masks. An outer parenthesis may wrap a
    // parenthesised number.
    let engine = engine();
    for (text, expected) in [
        ("ref-555-010-0199", "ref-[REDACTED:phone]"),
        ("tel.555-010-0199", "tel.[REDACTED:phone]"),
        (")-555-010-0199", ")-[REDACTED:phone]"),
        ("double ((555) 010-0199)", "double ([REDACTED:phone])"),
    ] {
        assert_eq!(
            engine.redact_text(text).text().expect("text"),
            expected,
            "{text}"
        );
    }
}

#[test]
fn a_bare_run_of_colons_is_not_an_address() {
    // `::` parses as the unspecified address, so a pattern of only colons used to be reported as a
    // finding. An address needs a hex digit.
    let engine = engine();
    for text in ["addr ::: up", "addr :: up", "addr : up"] {
        let result = engine.redact_text(text);
        assert_eq!(result.text().expect("text"), text, "{text}");
        assert!(!result.was_redacted(), "{text}: {result:?}");
    }
}

#[test]
fn a_run_of_short_digit_groups_stays_linear() {
    // The second shape the scan can be made to chew on: many space-separated short groups with no
    // hyphen anywhere. The candidate is bounded and the run is skipped whole.
    let engine = engine();
    let time = |repetitions: usize| -> f64 {
        let text = "1234 ".repeat(repetitions);
        let started = std::time::Instant::now();
        let _ = engine.redact_text(&text);
        started.elapsed().as_secs_f64()
    };
    let small = time(5_000).max(0.002);
    let large = time(50_000);
    assert!(
        large < small * 25.0,
        "20k chars took {small}s, 200k took {large}s"
    );
}

#[test]
fn a_long_formatted_run_does_not_loop_the_phone_scanner() {
    // The scan rejected the run as too long, then resumed at the token it was already on and never
    // advanced. A resume must move; these three are the shapes that found it.
    let engine = engine();
    assert_eq!(
        engine
            .redact_text("1234-5678-9012-3456")
            .text()
            .expect("text"),
        "1234-5678-9012-3456",
        "a 16-digit run that fails the card check is left whole"
    );
    assert_eq!(
        engine
            .redact_text("4111.1111.1111.1111")
            .text()
            .expect("text"),
        "[REDACTED:card_number]",
        "a dotted card number is a card, whatever its separators"
    );
    assert_eq!(
        engine
            .redact_text("order 1234-5678-9012-3456 555-010-0199")
            .text()
            .expect("text"),
        "order 1234-5678-9012-3456 [REDACTED:phone]",
        "the id is left whole and the number after it is masked"
    );
}
