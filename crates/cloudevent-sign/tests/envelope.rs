//! The envelope: attribute set, clock, ids, feed lines.
//!
//! Ported from `tests/test_events.py::TestCloudEventsEnvelope` and the `Event.line` / `read_feed`
//! round trip. Each test names the reference test it came from.

mod support;

use canonical_json::Value;
use cloudevent_sign::envelope::{days_in_month, format_utc, is_leap_year, parse_utc};
use cloudevent_sign::{
    Clock, Counter, Envelope, Error, Event, FixedClock, Outcome, Spec, envelope,
};

use support::{FixedId, NoId, created, failed, spec};

const EPOCH: i64 = 1_767_225_600; // 2026-01-01T00:00:00Z

// ported: tests/test_events.py::TestCloudEventsEnvelope::test_envelope_carries_the_cloudevents_10_attribute_set
#[test]
fn the_envelope_carries_the_cloudevent_attribute_set() {
    let envelope = envelope(
        &created(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("fixed-id-0001"),
    )
    .expect("an envelope");
    let value = envelope.to_value();

    assert_eq!(
        value.as_object().expect("an object")["specversion"],
        Value::Text("1.0".to_owned())
    );
    assert_eq!(
        value.as_object().expect("an object")["type"],
        Value::Text("tenant.namespace.created".to_owned())
    );
    assert_eq!(
        value.as_object().expect("an object")["datacontenttype"],
        Value::Text("application/json".to_owned())
    );
    assert_eq!(
        value.as_object().expect("an object")["subject"],
        Value::Text("namespace.provision".to_owned())
    );
    assert_eq!(
        value.as_object().expect("an object")["source"],
        Value::Text("/events/tenant-1/system-a".to_owned())
    );
    assert_eq!(
        value.as_object().expect("an object")["time"],
        Value::Text("2026-01-01T00:00:00Z".to_owned())
    );
    assert_eq!(
        value.as_object().expect("an object")["id"],
        Value::Text("fixed-id-0001".to_owned())
    );

    let data = value.as_object().expect("an object")["data"]
        .as_object()
        .expect("data is an object")
        .clone();
    assert_eq!(data["outcome"], Value::Text("ok".to_owned()));
    assert_eq!(data["tenant"], Value::Text("tenant-1".to_owned()));
    assert_eq!(data["detail"], Value::Null);
}

// ported: tests/test_events.py::TestCloudEventsEnvelope::test_each_envelope_gets_a_distinct_id
#[test]
fn each_envelope_gets_a_distinct_id() {
    let ids = Counter::new("event");
    let a = envelope(&created(), &spec(), &FixedClock(EPOCH), &ids).expect("an envelope");
    let b = envelope(&created(), &spec(), &FixedClock(EPOCH), &ids).expect("an envelope");
    assert_ne!(a.id, b.id);
}

// ported: tests/test_events.py::TestCloudEventsEnvelope::test_canonical_json_is_deterministic
#[test]
fn canonical_bytes_do_not_depend_on_the_order_keys_arrive_in() {
    let envelope =
        envelope(&created(), &spec(), &FixedClock(EPOCH), &FixedId("fixed")).expect("an envelope");
    let bytes = envelope.canonical().expect("canonical bytes");

    // Re-read the envelope from its own rendering: same document, different insertion order, and the
    // canonical form must be byte-identical or a verifier cannot recompute a signature.
    let rebuilt = Envelope::parse(&envelope.to_value()).expect("a parsed envelope");
    assert_eq!(rebuilt.canonical().expect("canonical bytes"), bytes);
}

#[test]
fn a_payload_cannot_overwrite_the_tenant_the_signature_covers() {
    // The reference spreads the caller's payload first and the envelope's own fields second. A port that
    // merged the other way would pass every fixture that does not try to forge one.
    let envelope =
        envelope(&created(), &spec(), &FixedClock(EPOCH), &FixedId("fixed")).expect("an envelope");
    let data = envelope
        .data
        .as_ref()
        .and_then(Value::as_object)
        .expect("data is an object")
        .clone();
    assert_eq!(data["tenant"], Value::Text("tenant-1".to_owned()));
    assert_eq!(data["actor"], Value::Text("user@example.test".to_owned()));
}

#[test]
fn a_failure_carries_its_reason_in_the_data() {
    let envelope =
        envelope(&failed(), &spec(), &FixedClock(EPOCH), &FixedId("fixed")).expect("an envelope");
    let data = envelope
        .data
        .as_ref()
        .and_then(Value::as_object)
        .expect("data is an object")
        .clone();
    assert_eq!(data["outcome"], Value::Text("failed".to_owned()));
    assert_eq!(data["detail"], Value::Text("backend refused".to_owned()));
}

// ported: tests/test_events.py::TestFeedSink (the `Event.line` / `read_feed` round trip)
#[test]
fn a_feed_line_round_trips() {
    let line = failed().line();
    assert_eq!(
        line,
        "tenant-1\tsystem-b\tnetwork.provision\tfailed\tsystem.provision.failed\tbackend refused"
    );
    let read = Event::parse_line(&line).expect("a parsed line");
    assert_eq!(read.tenant, "tenant-1");
    assert_eq!(read.system, "system-b");
    assert_eq!(read.procedure, "network.provision");
    assert_eq!(read.outcome, Outcome::Failed);
    assert_eq!(read.name, "system.provision.failed");
    assert_eq!(read.detail.as_deref(), Some("backend refused"));
}

#[test]
fn a_line_without_a_detail_has_five_fields() {
    let mut event = created();
    event.detail = None;
    assert_eq!(event.line().split('\t').count(), 5);
    assert_eq!(
        Event::parse_line(&event.line())
            .expect("a parsed line")
            .detail,
        None
    );
}

#[test]
fn a_detail_is_flattened_to_one_line() {
    // The feed's whole contract is one record per line: a reason carrying a newline would silently become
    // two records, and the second one would not parse.
    let mut event = failed();
    event.detail = Some("first\tsecond\nthird".to_owned());
    let line = event.line();
    assert_eq!(line.split('\n').count(), 1);
    assert_eq!(line.split('\t').count(), 6);
    assert_eq!(
        Event::parse_line(&line)
            .expect("a parsed line")
            .detail
            .as_deref(),
        Some("first second third")
    );
}

#[test]
fn a_short_line_is_refused() {
    assert!(matches!(
        Event::parse_line("tenant-1\tsystem-a"),
        Err(Error::Line(_))
    ));
    assert!(matches!(
        Event::parse_line("\tsystem-a\tprocedure\tok\tname"),
        Err(Error::Line(_))
    ));
}

#[test]
fn an_unknown_outcome_is_refused() {
    // The reference carried the outcome as free text. A typed outcome refuses a word nobody can
    // interpret, and the refusal names it.
    assert_eq!(Outcome::parse("ok").expect("known"), Outcome::Ok);
    assert_eq!(Outcome::parse("failed").expect("known"), Outcome::Failed);
    assert!(matches!(
        Outcome::parse("succeeded"),
        Err(Error::Outcome(_))
    ));
    assert!(matches!(
        Event::parse_line("tenant-1\tsystem-a\tprocedure\tsucceeded\tname"),
        Err(Error::Outcome(_))
    ));
}

#[test]
fn empty_required_fields_are_refused() {
    let spec = spec();
    let clock = FixedClock(EPOCH);
    let ids = FixedId("fixed");

    let mut event = created();
    event.name = String::new();
    assert!(matches!(
        envelope(&event, &spec, &clock, &ids),
        Err(Error::Empty("type"))
    ));

    let mut event = created();
    event.tenant = "  ".to_owned();
    assert!(matches!(
        envelope(&event, &spec, &clock, &ids),
        Err(Error::Empty("tenant"))
    ));

    let mut event = created();
    event.procedure = String::new();
    assert!(matches!(
        envelope(&event, &spec, &clock, &ids),
        Err(Error::Empty("subject"))
    ));
}

#[test]
fn a_tenant_that_carries_a_separator_is_refused() {
    // A tenant of `a/b` moves the event to another source, which is the attribute a consumer routes on.
    let mut event = created();
    event.tenant = "tenant-1/../tenant-2".to_owned();
    assert!(matches!(
        envelope(&event, &spec(), &FixedClock(EPOCH), &FixedId("fixed")),
        Err(Error::Attribute { name: "source", .. })
    ));
}

#[test]
fn an_id_source_that_returns_nothing_is_refused() {
    assert!(matches!(
        envelope(&created(), &spec(), &FixedClock(EPOCH), &NoId),
        Err(Error::Attribute { name: "id", .. })
    ));
}

#[test]
fn a_prefix_without_its_separators_is_refused() {
    // Without the trailing separator the source becomes `…/tenant-1system-a`, which is a different URI
    // and a different routing decision.
    assert!(matches!(
        Spec::new("/events"),
        Err(Error::Attribute { name: "source", .. })
    ));
    assert!(matches!(
        Spec::new("events/"),
        Err(Error::Attribute { name: "source", .. })
    ));
    assert!(matches!(
        Spec::new("/events/../"),
        Err(Error::Attribute { name: "source", .. })
    ));
    assert!(Spec::new("/events/").is_ok());
}

#[test]
fn an_envelope_without_a_datacontenttype_can_be_asked_for() {
    let spec = spec().without_datacontenttype();
    let envelope =
        envelope(&created(), &spec, &FixedClock(EPOCH), &FixedId("fixed")).expect("an envelope");
    assert!(envelope.datacontenttype.is_none());
    let value = envelope.to_value();
    assert!(
        value
            .as_object()
            .expect("an object")
            .get("datacontenttype")
            .is_none()
    );
}

// --- the clock -------------------------------------------------------------

#[test]
fn the_epoch_formats_as_the_reference_wrote_it() {
    assert_eq!(format_utc(0).expect("a timestamp"), "1970-01-01T00:00:00Z");
    assert_eq!(
        format_utc(EPOCH).expect("a timestamp"),
        "2026-01-01T00:00:00Z"
    );
    // A leap day, the last second of a year, and the last day this crate will write.
    assert_eq!(
        format_utc(1_709_164_800).expect("a timestamp"),
        "2024-02-29T00:00:00Z"
    );
    assert_eq!(
        format_utc(1_735_689_599).expect("a timestamp"),
        "2024-12-31T23:59:59Z"
    );
    assert_eq!(
        format_utc(253_402_300_799).expect("a timestamp"),
        "9999-12-31T23:59:59Z"
    );
}

#[test]
fn every_second_of_a_sample_year_round_trips() {
    // A civil-date conversion that is wrong by a day or a leap rule still passes a handful of fixtures.
    let mut epoch = 1_704_067_200; // 2024-01-01T00:00:00Z
    let end = epoch + 366 * 86_400;
    while epoch < end {
        let text = format_utc(epoch).expect("a timestamp");
        assert_eq!(
            parse_utc(&text).expect("a parsed timestamp"),
            epoch,
            "{text}"
        );
        epoch += 3_601;
    }
}

#[test]
fn a_clock_before_the_epoch_is_a_fault_not_a_timestamp() {
    assert!(matches!(format_utc(-1), Err(Error::Time(_))));
}

#[test]
fn a_timestamp_this_crate_would_not_have_written_is_refused() {
    for text in [
        "2026-01-01T00:00:00.000Z", // a fraction: strftime with this format has none
        "2026-01-01T00:00:00+00:00", // an offset instead of Z
        "2026-01-01 00:00:00Z",     // a space instead of T
        "2026-02-30T00:00:00Z",     // a day February does not have
        "2026-13-01T00:00:00Z",     // a month that does not exist
        "2026-01-01T24:00:00Z",     // an hour out of range
        "2026-01-01T00:60:00Z",     // a minute out of range
        "2026-01-01T00:00:60Z",     // a leap second: this crate never writes one
        "0000-01-01T00:00:00Z",     // before the epoch
        "2026-1-01T00:00:00Z",      // not zero padded
        "2026-01-01T00:00:00",      // no Z
    ] {
        assert!(
            matches!(parse_utc(text), Err(Error::Time(_))),
            "{text} parsed"
        );
    }
}

#[test]
fn a_leap_year_follows_the_gregorian_rule() {
    assert!(is_leap_year(2024));
    assert!(!is_leap_year(2025));
    assert!(!is_leap_year(1900));
    assert!(is_leap_year(2000));
    assert_eq!(days_in_month(2024, 2), 29);
    assert_eq!(days_in_month(2025, 2), 28);
    assert_eq!(days_in_month(2026, 4), 30);
    assert_eq!(days_in_month(2026, 12), 31);
}

// --- parsing back ----------------------------------------------------------

#[test]
fn an_envelope_round_trips_through_its_own_value() {
    let original =
        envelope(&created(), &spec(), &FixedClock(EPOCH), &FixedId("fixed")).expect("an envelope");
    let parsed = Envelope::parse(&original.to_value()).expect("a parsed envelope");
    assert_eq!(parsed.id, original.id);
    assert_eq!(parsed.source, original.source);
    assert_eq!(parsed.kind, original.kind);
    assert_eq!(parsed.time, original.time);
    assert_eq!(parsed.subject, original.subject);
    assert_eq!(parsed.datacontenttype, original.datacontenttype);
    assert_eq!(parsed.data, original.data);
    assert_eq!(parsed.to_value(), original.to_value());
}

#[test]
fn a_missing_required_attribute_is_refused() {
    for attribute in ["specversion", "id", "source", "type", "time"] {
        let value = envelope(&created(), &spec(), &FixedClock(EPOCH), &FixedId("fixed"))
            .expect("an envelope")
            .to_value();
        let Value::Object(mut map) = value else {
            panic!("an envelope is an object")
        };
        map.remove(attribute);
        assert!(
            matches!(
                Envelope::parse(&Value::Object(map)),
                Err(Error::Attribute { name, .. }) if name == attribute
            ),
            "{attribute} was accepted when missing"
        );
    }
}

#[test]
fn an_empty_required_attribute_is_refused() {
    let value = envelope(&created(), &spec(), &FixedClock(EPOCH), &FixedId("fixed"))
        .expect("an envelope")
        .to_value();
    let Value::Object(mut map) = value else {
        panic!("an envelope is an object")
    };
    map.insert("source".to_owned(), Value::Text(String::new()));
    assert!(matches!(
        Envelope::parse(&Value::Object(map)),
        Err(Error::Attribute { name: "source", .. })
    ));
}

#[test]
fn a_wrong_specversion_is_refused() {
    let value = envelope(&created(), &spec(), &FixedClock(EPOCH), &FixedId("fixed"))
        .expect("an envelope")
        .to_value();
    let Value::Object(mut map) = value else {
        panic!("an envelope is an object")
    };
    map.insert("specversion".to_owned(), Value::Text("0.3".to_owned()));
    assert!(matches!(
        Envelope::parse(&Value::Object(map)),
        Err(Error::SpecVersion(_))
    ));
}

#[test]
fn a_wrongly_typed_attribute_is_refused() {
    let value = envelope(&created(), &spec(), &FixedClock(EPOCH), &FixedId("fixed"))
        .expect("an envelope")
        .to_value();
    let Value::Object(mut map) = value else {
        panic!("an envelope is an object")
    };
    map.insert("id".to_owned(), Value::Integer(7));
    assert!(matches!(
        Envelope::parse(&Value::Object(map)),
        Err(Error::Attribute { name: "id", .. })
    ));
}

#[test]
fn an_envelope_that_is_not_an_object_is_refused() {
    assert!(matches!(
        Envelope::parse(&Value::Text("not an envelope".to_owned())),
        Err(Error::Shape(_))
    ));
}

#[test]
fn extension_attributes_are_kept_and_signed() {
    // CloudEvents allows extension attributes; a signature that covered only the ones this crate knows
    // would leave the rest editable.
    let value = envelope(&created(), &spec(), &FixedClock(EPOCH), &FixedId("fixed"))
        .expect("an envelope")
        .to_value();
    let Value::Object(mut map) = value else {
        panic!("an envelope is an object")
    };
    map.insert(
        "traceparent".to_owned(),
        Value::Text("00-abc-def-01".to_owned()),
    );
    let parsed = Envelope::parse(&Value::Object(map)).expect("a parsed envelope");
    assert_eq!(
        parsed.extensions.get("traceparent"),
        Some(&Value::Text("00-abc-def-01".to_owned()))
    );
    let bytes = parsed.canonical().expect("canonical bytes");
    let text = String::from_utf8(bytes).expect("utf-8");
    assert!(text.contains("\"traceparent\":\"00-abc-def-01\""), "{text}");
}

#[test]
fn an_extension_that_would_shadow_a_reserved_attribute_is_refused() {
    let value = envelope(&created(), &spec(), &FixedClock(EPOCH), &FixedId("fixed"))
        .expect("an envelope")
        .to_value();
    let Value::Object(mut map) = value else {
        panic!("an envelope is an object")
    };
    // A reserved name is read as the attribute it is, so it is not an extension; what must be refused is
    // an extension *name* that cannot be canonicalised predictably.
    map.insert("TraceParent".to_owned(), Value::Text("upper".to_owned()));
    assert!(matches!(
        Envelope::parse(&Value::Object(map)),
        Err(Error::Attribute {
            name: "extension",
            ..
        })
    ));
}

#[test]
fn structured_content_must_be_an_object() {
    let value = envelope(&created(), &spec(), &FixedClock(EPOCH), &FixedId("fixed"))
        .expect("an envelope")
        .to_value();
    let Value::Object(mut map) = value else {
        panic!("an envelope is an object")
    };
    map.insert("data".to_owned(), Value::Text("a string".to_owned()));
    assert!(matches!(
        Envelope::parse(&Value::Object(map)),
        Err(Error::Attribute { name: "data", .. })
    ));
}

#[test]
fn a_float_in_the_payload_cannot_be_canonicalised() {
    // The canonical rule refuses floats rather than approximating them, so an envelope holding one has no
    // bytes for a signature to cover. The refusal names the path.
    let mut event = created();
    event.data.insert("ratio".to_owned(), Value::Float(0.5));
    let envelope = envelope(&event, &spec(), &FixedClock(EPOCH), &FixedId("fixed"))
        .expect("the envelope is built; canonicalisation is where it stops");
    match envelope.canonical() {
        Err(Error::Canonical(error)) => assert!(error.path().contains("ratio"), "{error}"),
        other => panic!("expected a canonicalisation refusal, got {other:?}"),
    }
}

#[test]
fn a_non_ascii_key_cannot_be_canonicalised() {
    let mut event = created();
    event
        .data
        .insert("clé".to_owned(), Value::Text("x".to_owned()));
    let envelope = envelope(&event, &spec(), &FixedClock(EPOCH), &FixedId("fixed"))
        .expect("the envelope is built");
    assert!(matches!(envelope.canonical(), Err(Error::Canonical(_))));
}

#[test]
fn a_clock_is_read_once_per_envelope() {
    // A clock read twice (once for validation, once for the attribute) can straddle a second boundary.
    #[derive(Debug)]
    struct Counting(std::sync::atomic::AtomicUsize);
    impl Clock for Counting {
        fn epoch_seconds(&self) -> i64 {
            let n = self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            EPOCH + i64::try_from(n).expect("small")
        }
    }
    let clock = Counting(std::sync::atomic::AtomicUsize::new(0));
    let envelope = envelope(&created(), &spec(), &clock, &FixedId("fixed")).expect("an envelope");
    assert_eq!(envelope.time, "2026-01-01T00:00:00Z");
    assert_eq!(clock.0.load(std::sync::atomic::Ordering::Relaxed), 1);
}

#[test]
fn a_tenant_of_two_characters_is_not_a_source_wildcard() {
    // The source is built by concatenation, not matched, but a test that pinned only the happy path would
    // let a later change to prefix matching go unnoticed.
    let mut event = created();
    event.tenant = "t1".to_owned();
    event.system = "t10".to_owned();
    let envelope =
        envelope(&event, &spec(), &FixedClock(EPOCH), &FixedId("fixed")).expect("an envelope");
    assert_eq!(envelope.source, "/events/t1/t10");
}
