//! The bounded cache: what counts as a use, what is evicted, and what a bound of zero means.
//!
//! Recency here is a sequence number rather than a timestamp, so every case below is a statement
//! about the order of calls and nothing about when they happened. That is the property under test:
//! the eviction rule must be reproducible from the call log alone, with no clock and no hash seed
//! able to change the answer.

use decision_cache_hysteresis::{DecisionCache, PutOutcome};

const EVICTED_A: &str = "the entry for a should have been evicted";

fn key(name: &str) -> String {
    name.to_owned()
}

fn cache(bound: usize) -> DecisionCache<String, &'static str> {
    DecisionCache::new(bound)
}

#[test]
fn a_put_into_a_cache_with_room_inserts() {
    let mut cache = cache(3);
    assert_eq!(cache.put(key("a"), "value-a"), PutOutcome::Inserted);
    assert_eq!(cache.len(), 1);
    assert!(!cache.is_empty());
    assert_eq!(cache.bound(), 3);
}

#[test]
fn a_get_returns_the_value_that_was_stored() {
    let mut cache = cache(3);
    cache.put(key("a"), "value-a");
    assert_eq!(cache.get(&key("a")), Some(&"value-a"));
}

#[test]
fn a_get_of_a_key_that_is_not_held_misses() {
    let mut cache = cache(3);
    cache.put(key("a"), "value-a");
    assert_eq!(cache.get(&key("b")), None);
    assert_eq!(cache.len(), 1);
}

#[test]
fn a_put_on_a_key_that_is_held_replaces_the_value() {
    let mut cache = cache(3);
    cache.put(key("a"), "value-a");
    assert_eq!(
        cache.put(key("a"), "value-a2"),
        PutOutcome::Replaced {
            previous: "value-a"
        }
    );
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.get(&key("a")), Some(&"value-a2"));
}

#[test]
fn the_least_recently_used_entry_is_evicted_when_the_bound_is_reached() {
    let mut cache = cache(3);
    cache.put(key("a"), "value-a");
    cache.put(key("b"), "value-b");
    cache.put(key("c"), "value-c");
    assert_eq!(
        cache.put(key("d"), "value-d"),
        PutOutcome::Evicted {
            key: key("a"),
            value: "value-a"
        }
    );
    assert_eq!(cache.len(), 3);
    assert_eq!(cache.get(&key("a")), None, "{EVICTED_A}");
    assert_eq!(cache.get(&key("b")), Some(&"value-b"));
    assert_eq!(cache.get(&key("c")), Some(&"value-c"));
    assert_eq!(cache.get(&key("d")), Some(&"value-d"));
}

#[test]
fn a_get_makes_an_entry_the_most_recently_used() {
    let mut cache = cache(3);
    cache.put(key("a"), "value-a");
    cache.put(key("b"), "value-b");
    cache.put(key("c"), "value-c");
    assert_eq!(cache.get(&key("a")), Some(&"value-a"));
    assert_eq!(
        cache.put(key("d"), "value-d"),
        PutOutcome::Evicted {
            key: key("b"),
            value: "value-b"
        }
    );
    assert_eq!(cache.get(&key("a")), Some(&"value-a"));
}

#[test]
fn a_put_on_a_held_key_makes_it_the_most_recently_used() {
    let mut cache = cache(2);
    cache.put(key("a"), "value-a");
    cache.put(key("b"), "value-b");
    cache.put(key("a"), "value-a2");
    assert_eq!(
        cache.put(key("c"), "value-c"),
        PutOutcome::Evicted {
            key: key("b"),
            value: "value-b"
        }
    );
    assert_eq!(cache.get(&key("a")), Some(&"value-a2"));
}

#[test]
fn a_miss_does_not_change_what_will_be_evicted() {
    let mut cache = cache(2);
    cache.put(key("a"), "value-a");
    cache.put(key("b"), "value-b");
    assert_eq!(cache.get(&key("never stored")), None);
    assert_eq!(
        cache.put(key("c"), "value-c"),
        PutOutcome::Evicted {
            key: key("a"),
            value: "value-a"
        }
    );
}

#[test]
fn an_evicted_key_can_be_stored_again() {
    let mut cache = cache(1);
    cache.put(key("a"), "value-a");
    assert_eq!(
        cache.put(key("b"), "value-b"),
        PutOutcome::Evicted {
            key: key("a"),
            value: "value-a"
        }
    );
    assert_eq!(
        cache.put(key("a"), "value-a2"),
        PutOutcome::Evicted {
            key: key("b"),
            value: "value-b"
        }
    );
    assert_eq!(cache.get(&key("a")), Some(&"value-a2"));
    assert_eq!(cache.get(&key("b")), None);
}

#[test]
fn a_bound_of_zero_stores_nothing() {
    let mut cache = cache(0);
    assert_eq!(cache.bound(), 0);
    assert_eq!(
        cache.put(key("a"), "value-a"),
        PutOutcome::NotStored { value: "value-a" }
    );
    assert_eq!(cache.len(), 0);
    assert!(cache.is_empty());
    assert_eq!(cache.get(&key("a")), None);
}

#[test]
fn the_cache_never_holds_more_than_the_bound() {
    let mut cache = cache(4);
    for index in 0..50 {
        let name = format!("key-{index}");
        let outcome = cache.put(name.clone(), "value");
        assert!(cache.len() <= 4, "the bound was exceeded by {name}");
        if index < 4 {
            assert_eq!(outcome, PutOutcome::Inserted);
        } else {
            assert!(matches!(outcome, PutOutcome::Evicted { .. }));
        }
    }
    assert_eq!(cache.len(), 4);
}

#[test]
fn two_caches_fed_the_same_calls_evict_the_same_keys() {
    // A hash map's iteration order depends on its seed, so a shared script run on two caches is
    // the cheapest way to catch an eviction rule that reads iteration order instead of the
    // sequence numbers.
    fn run() -> Vec<String> {
        let mut cache = cache(3);
        let mut evicted = Vec::new();
        let mut put =
            |cache: &mut DecisionCache<String, &'static str>, name: &str, value: &'static str| {
                if let PutOutcome::Evicted { key, .. } = cache.put(key(name), value) {
                    evicted.push(key);
                }
            };
        put(&mut cache, "a", "value-a");
        put(&mut cache, "b", "value-b");
        put(&mut cache, "c", "value-c");
        assert_eq!(cache.get(&key("a")), Some(&"value-a"));
        put(&mut cache, "d", "value-d");
        assert_eq!(cache.get(&key("c")), Some(&"value-c"));
        put(&mut cache, "e", "value-e");
        put(&mut cache, "f", "value-f");
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get(&key("c")), Some(&"value-c"));
        assert_eq!(cache.get(&key("e")), Some(&"value-e"));
        assert_eq!(cache.get(&key("f")), Some(&"value-f"));
        evicted
    }

    let first = run();
    let second = run();
    assert_eq!(first, vec![key("b"), key("a"), key("d")]);
    assert_eq!(first, second);
}
