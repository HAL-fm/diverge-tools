//! A bounded least-recently-used map, ordered by a counter instead of by a clock.
//!
//! The cache holds the decision an agent already made for a key so that it does not pay for the
//! same decision twice. It is bounded, because the keys arrive from a world that does not promise
//! to stop, and it evicts least-recently-used first, because the keys least worth keeping are the
//! ones nobody has asked about in the longest time.
//!
//! # "Used" means a `get` or a `put`
//!
//! Both touch the entry: [`DecisionCache::get`] on a key that is present, and [`DecisionCache::put`]
//! on a key that is present, each make that entry the most recently used. A `get` that misses
//! touches nothing, and a `put` that inserts a new key is by definition the most recent.
//!
//! # Recency is a sequence number, not a timestamp
//!
//! Every `get` and every `put` takes the next number from one counter, and the entry holding the
//! lowest number is the one evicted. This crate therefore needs no clock for the cache at all, and
//! it gets three things from that:
//!
//! - two operations the clock cannot tell apart - the same nanosecond, a coarse clock that has not
//!   ticked - are still ordered, so a test cannot flake on a timer resolution;
//! - eviction reads a single ordered map and pops its first entry, so it cannot depend on a hash
//!   seed, on insertion order, or on the order a `HashMap` happens to iterate in;
//! - the rule is checkable by reading it: the smallest sequence number is the least recently used,
//!   because every use writes a larger one.
//!
//! Sequence numbers are unique among the entries present, which is what makes "the smallest" a
//! single entry rather than a set. A wrap of the `u64` counter would take `2^64` calls.
//!
//! # Zero bound
//!
//! [`DecisionCache::new`] with a bound of zero is a cache that stores nothing: `len` is zero,
//! `get` misses every key, and `put` hands the value straight back as [`PutOutcome::NotStored`].
//! It is a defined configuration, not a panic and not a silently unbounded map - a caller that
//! computes its bound from a setting can pass zero through without a special case.
//!
//! # The evicted entry is returned
//!
//! A `put` that evicts tells the caller which key and value went, as
//! [`PutOutcome::Evicted`]. A cache that hid that would leave a caller unable to distinguish "I
//! stored this" from "I stored this by dropping something else", which is the difference between a
//! cache and a store that loses writes.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

/// What a [`DecisionCache::put`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PutOutcome<K, V> {
    /// There was room, and the entry went in as the most recently used.
    Inserted,
    /// The key was already present. Its value was replaced by the new one and the entry became the
    /// most recently used; `previous` is what it held before.
    Replaced {
        /// The value the key held before this call.
        previous: V,
    },
    /// The cache was full. The least recently used entry was removed to make room, and the new
    /// entry went in as the most recently used; `key` and `value` are the entry that went.
    Evicted {
        /// The key of the entry that was removed.
        key: K,
        /// The value of the entry that was removed.
        value: V,
    },
    /// The bound is zero, so nothing is stored and the value comes back unchanged.
    NotStored {
        /// The value that was offered and not stored.
        value: V,
    },
}

/// A bounded map with least-recently-used eviction, keyed by whatever the caller decides.
///
/// Recency is a logical sequence number, so two caches fed the same calls evict the same keys with
/// no dependence on a clock or on a hash seed. See the [module docs](self) for the rule and for
/// what a bound of zero means.
#[derive(Debug, Clone)]
pub struct DecisionCache<K, V> {
    bound: usize,
    /// Key to the sequence number of its most recent use.
    index: HashMap<K, u64>,
    /// Sequence number to the entry, so the least recently used is the first key.
    order: BTreeMap<u64, (K, V)>,
    sequence: u64,
}

impl<K: Eq + Hash + Clone, V> DecisionCache<K, V> {
    /// A cache holding at most `bound` entries.
    ///
    /// A bound of zero stores nothing and is not an error: `get` misses and `put` returns the value.
    #[must_use]
    pub fn new(bound: usize) -> Self {
        Self {
            bound,
            index: HashMap::new(),
            order: BTreeMap::new(),
            sequence: 0,
        }
    }

    /// The bound this cache was built with.
    #[must_use]
    pub const fn bound(&self) -> usize {
        self.bound
    }

    /// How many entries are held right now. Never more than the bound.
    #[must_use]
    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// Whether the cache holds nothing, which is always true at a bound of zero.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// The value held for `key`, if any, making that entry the most recently used.
    ///
    /// A miss changes nothing: it does not create an entry and it does not reorder one.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        let sequence = *self.index.get(key)?;
        let (stored_key, value) = self.order.remove(&sequence)?;
        let fresh = self.next_sequence();
        if let Some(slot) = self.index.get_mut(key) {
            *slot = fresh;
        }
        self.order.insert(fresh, (stored_key, value));
        self.order.get(&fresh).map(|(_, value)| value)
    }

    /// Store `value` for `key`, evicting the least recently used entry if the bound is reached.
    ///
    /// A key that is already present is replaced in place - same key, new value - and becomes the
    /// most recently used. A key that is not present takes the next slot, evicting one entry when
    /// there is no room, and the eviction is reported in the returned outcome.
    pub fn put(&mut self, key: K, value: V) -> PutOutcome<K, V> {
        if self.bound == 0 {
            return PutOutcome::NotStored { value };
        }
        if let Some(sequence) = self.index.get(&key).copied()
            && let Some((_stored_key, previous)) = self.order.remove(&sequence)
        {
            let fresh = self.next_sequence();
            self.index.insert(key.clone(), fresh);
            self.order.insert(fresh, (key, value));
            return PutOutcome::Replaced { previous };
        }
        let evicted = if self.order.len() >= self.bound {
            self.order.pop_first().map(|(_, (key, value))| {
                self.index.remove(&key);
                (key, value)
            })
        } else {
            None
        };
        let fresh = self.next_sequence();
        self.index.insert(key.clone(), fresh);
        self.order.insert(fresh, (key, value));
        match evicted {
            Some((key, value)) => PutOutcome::Evicted { key, value },
            None => PutOutcome::Inserted,
        }
    }

    /// The next sequence number, which is larger than every number handed out before.
    fn next_sequence(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }
}
