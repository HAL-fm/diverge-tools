//! Delivery: one record, many sinks, per-sink isolation.
//!
//! Ported from `tests/test_events.py::TestFanout` and `TestWebhookSink`
//! (`test_a_dead_consumer_is_counted_not_raised`).

mod support;

use cloudevent_sign::{Fanout, FixedClock, HmacSha256, Record, SinkError};

use support::{Captured, FixedId, created, failed, spec};

const EPOCH: i64 = 1_767_225_600;

fn record() -> Record {
    let key = HmacSha256::new(&[b'k'; 32]).expect("a key");
    Record::sign(
        &created(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("fixed"),
        &key,
    )
    .expect("a record")
}

// ported: tests/test_events.py::TestFanout::test_fans_one_event_to_every_subscriber
#[test]
fn one_record_reaches_every_sink() {
    let mut fanout = Fanout::new();
    let a = std::sync::Arc::new(Captured::accepting("a"));
    let b = std::sync::Arc::new(Captured::accepting("b"));
    assert!(fanout.subscribe(Box::new(a.clone())));
    assert!(fanout.subscribe(Box::new(b.clone())));

    let failures = fanout.publish(&record());
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(a.count(), 1);
    assert_eq!(b.count(), 1);
    assert_eq!(a.records(), b.records());
}

// ported: tests/test_events.py::TestFanout::test_failing_subscriber_does_not_block_others
#[test]
fn a_failing_sink_does_not_block_the_others() {
    let mut fanout = Fanout::new();
    let bad = std::sync::Arc::new(Captured::refusing("bad"));
    let good = std::sync::Arc::new(Captured::accepting("good"));
    assert!(fanout.subscribe(Box::new(bad.clone())));
    assert!(fanout.subscribe(Box::new(good.clone())));

    let failures = fanout.publish(&record());
    assert_eq!(failures.len(), 1, "one sink refused");
    assert_eq!(failures[0].sink, "bad");
    assert_eq!(failures[0].error, SinkError::new("bad is unavailable"));
    assert_eq!(
        good.count(),
        1,
        "the healthy sink still received the record"
    );
    assert_eq!(bad.count(), 0);
}

// ported: tests/test_events.py::TestFanout::test_delivery_in_registration_order
#[test]
fn delivery_is_in_registration_order() {
    use std::sync::{Arc, Mutex};

    #[derive(Debug)]
    struct Order(Arc<Mutex<Vec<&'static str>>>, &'static str);
    impl cloudevent_sign::Sink for Order {
        fn name(&self) -> &str {
            self.1
        }
        fn deliver(&self, _record: &Record) -> Result<(), SinkError> {
            self.0.lock().expect("a lock").push(self.1);
            Ok(())
        }
    }

    let order = Arc::new(Mutex::new(Vec::new()));
    let mut fanout = Fanout::new();
    fanout.subscribe(Box::new(Order(order.clone(), "first")));
    fanout.subscribe(Box::new(Order(order.clone(), "second")));
    fanout.subscribe(Box::new(Order(order.clone(), "third")));
    fanout.publish(&record());
    assert_eq!(*order.lock().expect("a lock"), ["first", "second", "third"]);
}

// ported: tests/test_events.py::TestFanout::test_deduplicates_subscribers
#[test]
fn a_duplicate_registration_is_refused() {
    // The reference deduplicated by object identity. A trait object has no identity to compare, so the
    // sink's name — the thing a failure report already identifies it by — is the key. Delivering twice to
    // one consumer is the failure this prevents.
    let mut fanout = Fanout::new();
    let sink = std::sync::Arc::new(Captured::accepting("audit"));
    assert!(fanout.subscribe(Box::new(sink.clone())));
    assert!(!fanout.subscribe(Box::new(sink.clone())));
    assert_eq!(fanout.len(), 1);
    fanout.publish(&record());
    assert_eq!(sink.count(), 1);
}

#[test]
fn unsubscribe_removes_by_predicate_and_counts() {
    // The reference used this to replace a signing sink rather than stack a second one on the feed.
    let mut fanout = Fanout::new();
    fanout.subscribe(Box::new(Captured::accepting("feed")));
    fanout.subscribe(Box::new(Captured::accepting("queue")));
    assert_eq!(fanout.len(), 2);

    let removed = fanout.unsubscribe_all(|sink| sink.name() == "feed");
    assert_eq!(removed, 1);
    assert_eq!(fanout.len(), 1);
    assert_eq!(fanout.unsubscribe_all(|_| false), 0);
}

#[test]
fn an_empty_fanout_publishes_nothing_and_reports_nothing() {
    let fanout = Fanout::new();
    assert!(fanout.is_empty());
    assert!(fanout.publish(&record()).is_empty());
}

#[test]
fn a_sink_can_refuse_with_its_own_vocabulary() {
    // The sink error is a newtype, so a filesystem and a queue say what they mean.
    let mut fanout = Fanout::new();
    #[derive(Debug)]
    struct Disk;
    impl cloudevent_sign::Sink for Disk {
        fn name(&self) -> &str {
            "disk"
        }
        fn deliver(&self, _record: &Record) -> Result<(), SinkError> {
            Err(SinkError::new("no space left on device"))
        }
    }
    fanout.subscribe(Box::new(Disk));
    let failures = fanout.publish(&record());
    assert_eq!(failures[0].error.message(), "no space left on device");
    assert_eq!(failures[0].to_string(), "disk: no space left on device");
}

#[test]
fn a_delivery_failure_never_stops_the_publisher() {
    // The property the reference states as "isolation": publishing returns normally however many sinks
    // refuse, and the caller decides what a failure means.
    let mut fanout = Fanout::new();
    for name in ["one", "two", "three"] {
        fanout.subscribe(Box::new(Captured::refusing(name)));
    }
    let failures = fanout.publish(&record());
    assert_eq!(failures.len(), 3);
    assert_eq!(
        failures.iter().map(|f| f.sink.as_str()).collect::<Vec<_>>(),
        ["one", "two", "three"]
    );
}

#[test]
fn the_record_delivered_to_several_sinks_is_the_same_signed_bytes() {
    // Signing once and delivering many is the point of a fan-out: two sinks that received the same record
    // verify with the same key, and neither got a re-signed variant.
    let mut fanout = Fanout::new();
    let a = std::sync::Arc::new(Captured::accepting("a"));
    let b = std::sync::Arc::new(Captured::accepting("b"));
    fanout.subscribe(Box::new(a.clone()));
    fanout.subscribe(Box::new(b.clone()));

    let key = HmacSha256::new(&[b'k'; 32]).expect("a key");
    let signed = record();
    fanout.publish(&signed);
    let from_a = &a.records()[0];
    let from_b = &b.records()[0];
    assert_eq!(from_a.signature, from_b.signature);
    from_a.verify(&key).expect("a verifies");
    from_b.verify(&key).expect("b verifies");

    // And a different event signs differently, so the equality above is not vacuous.
    let other = Record::sign(
        &failed(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("other"),
        &key,
    )
    .expect("another record");
    assert_ne!(other.signature, from_a.signature);
}
