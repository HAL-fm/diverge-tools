//! Reactions rolled up onto their target, in an order that does not depend on how they arrived.
//!
//! A reaction is an annotation: an event that names a target and a key, and nothing else. Rolling a
//! page of them up onto a page of records is a count per key, and a count is commutative - but the
//! *rendering* of that count is not, if the order the keys were first seen is what the map happens to
//! remember. The reference kept a plain dictionary, so `heart, rocket` and `rocket, heart` produced
//! the same counts and printed differently:
//!
//! ```text
//! arrival heart, heart, rocket   reference: heart=2 rocket=1   this crate: heart=2 rocket=1
//! arrival rocket, heart, heart   reference: rocket=1 heart=2   this crate: heart=2 rocket=1
//! ```
//!
//! Both lines are in `tests/vectors/reference.json`. This crate sorts each record's reactions by key,
//! byte order, after the roll-up, so two arrivals that agree on the counts agree on the line.
//!
//! # A favourite is an annotation too
//!
//! One source shape calls it a favourite and another calls it a reaction; both are an event that
//! names a target and a key. This crate does not carry a taxonomy of either: the caller decides what
//! key a favourite carries (a star, a heart, the word itself) and hands it over as one
//! [`ReactionEvent`]. The roll-up is key-agnostic, so a page of favourites and a page of reactions
//! aggregate the same way, and a record can carry both without either being privileged.
//!
//! # What counts, and what does not
//!
//! - An event that is not an annotation is ignored, whatever it names.
//! - An event with no target, or a target no record has, is ignored. It is not an error: a page of
//!   records and a page of reactions are read at different times and rarely line up exactly.
//! - An event with no key, or an empty one, is ignored.
//! - **A duplicate annotation counts twice.** The reference counted events, not senders, and a record
//!   of how many annotations carried a key is what it stored. This crate keeps that behaviour
//!   deliberately: whether two identical annotations are one reaction or two is a question about the
//!   sender, and the sender is not part of the shape this crate was given.
//!
//! # Ordering
//!
//! The events are read in the order given - counts do not depend on it - and every record that
//! received at least one reaction has its list re-sorted by key. A record that received none keeps
//! exactly the list it had, so a caller that built one by hand is not surprised by a reordering it
//! did not ask for. The page of records keeps its own order too: a roll-up re-sorts each record's
//! keys and never moves a record, so the order the caller paginated in survives the roll-up exactly
//! as it survives the mappers.

use std::collections::BTreeMap;

use crate::record::{Post, Reaction};

/// One annotation event, as the adapter read it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReactionEvent<'a> {
    /// The id of the record this reaction is for.
    pub target: Option<&'a str>,
    /// The reaction itself.
    pub key: Option<&'a str>,
    /// Whether the event is an annotation relation at all.
    ///
    /// The adapter resolves the relation shape, which has more than one spelling; a `false` here
    /// means the event names a target for some other reason and is not a reaction.
    pub is_annotation: bool,
}

/// Roll a page of annotation events up onto a page of records.
///
/// A record is matched by exact id, first match wins, so a page that carries the same id twice
/// aggregates onto the first record only - the reference's map did the same, keeping the last one,
/// and neither answer is better for a page that is already broken.
pub fn apply_reactions(posts: &mut [Post], events: &[ReactionEvent<'_>]) {
    let mut touched: Vec<usize> = Vec::new();
    let mut counts: BTreeMap<usize, BTreeMap<String, u64>> = BTreeMap::new();

    for event in events {
        if !event.is_annotation {
            continue;
        }
        let (Some(target), Some(key)) = (event.target, event.key) else {
            continue;
        };
        if key.is_empty() {
            continue;
        }
        let Some(index) = posts.iter().position(|post| post.id == target) else {
            continue;
        };
        let entry = counts.entry(index).or_default();
        *entry.entry(key.to_owned()).or_insert(0) += 1;
        if !touched.contains(&index) {
            touched.push(index);
        }
    }

    for index in touched {
        let Some(added) = counts.remove(&index) else {
            continue;
        };
        let post = &mut posts[index];
        let mut merged: BTreeMap<String, u64> = post
            .reactions
            .iter()
            .map(|reaction| (reaction.key.clone(), reaction.count))
            .collect();
        for (key, count) in added {
            *merged.entry(key).or_insert(0) += count;
        }
        post.reactions = merged
            .into_iter()
            .map(|(key, count)| Reaction { key, count })
            .collect();
    }
}

/// The roll-up of one page of events, without a page of records to put it on.
///
/// A caller that only wants the tally - to compare two arrivals, or to show a summary before the
/// records are read - asks for it directly. The result is sorted by key, so it is the same list for
/// every arrival order.
#[must_use]
pub fn roll_up(events: &[ReactionEvent<'_>]) -> Vec<Reaction> {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for event in events {
        if !event.is_annotation {
            continue;
        }
        let Some(key) = event.key.filter(|key| !key.is_empty()) else {
            continue;
        };
        *counts.entry(key.to_owned()).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .map(|(key, count)| Reaction { key, count })
        .collect()
}
