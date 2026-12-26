//! The allow matrix: which source may reach which target, keyed by network or by realm.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::refusal::Refusal;

/// The target entry that admits every target.
pub const WILDCARD: &str = "*";

/// Which key of the allow matrix admitted a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    /// Only the source network's own key listed the target.
    Network,
    /// Only the realm's key listed the target.
    Realm,
    /// Both keys listed the target.
    Both,
    /// Neither key listed the target by name; a wildcard entry did.
    Wildcard,
}

impl Match {
    /// The match's stable name, for a log line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Network => "network key",
            Self::Realm => "realm key",
            Self::Both => "both keys",
            Self::Wildcard => "wildcard",
        }
    }
}

impl fmt::Display for Match {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An allow matrix, keyed by source network or by tenant realm.
///
/// Both keys are read for one request and their target lists are unioned, so a realm can authorize a
/// target for every network it owns while a single network narrows itself further. `"*"` is a wildcard
/// as a target value; as a key it is a literal key, which is the reference's semantics and is kept.
///
/// Insertion refuses a blank key or a blank target ([`Refusal::InvalidAllowMatrix`]): a blank entry
/// authorizes a name that should never have reached a decision. An entry whose target list is empty is
/// legal config and authorizes nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllowMatrix {
    entries: BTreeMap<String, Vec<String>>,
}

impl AllowMatrix {
    /// An empty matrix, to build up with [`insert`](Self::insert).
    ///
    /// An empty matrix authorizes nothing and [`Guard::new`](crate::Guard::new) refuses to wrap one,
    /// so this builder has no permissive resting state.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Build a matrix from `(key, targets)` pairs, refusing a blank key or target.
    pub fn from_pairs<I, K, T, S>(pairs: I) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = (K, T)>,
        K: Into<String>,
        T: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut matrix = Self::new();
        for (key, targets) in pairs {
            matrix.insert(key, targets)?;
        }
        Ok(matrix)
    }

    /// Add one key and the targets it authorizes, replacing any list already stored under it.
    ///
    /// A blank key or a blank target is refused; the wildcard is a legal target.
    pub fn insert<K, T, S>(&mut self, key: K, targets: T) -> Result<(), Refusal>
    where
        K: Into<String>,
        T: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let key = key.into();
        if key.trim().is_empty() {
            return Err(Refusal::InvalidAllowMatrix {
                key,
                problem: "the key is blank",
            });
        }
        let mut list = Vec::new();
        for target in targets {
            let target = target.into();
            if target.trim().is_empty() {
                return Err(Refusal::InvalidAllowMatrix {
                    key,
                    problem: "a target is blank",
                });
            }
            list.push(target);
        }
        self.entries.insert(key, list);
        Ok(())
    }

    /// Whether the matrix holds no key at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many keys the matrix holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The matrix's keys and their target lists, in key order.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.entries
            .iter()
            .map(|(key, targets)| (key.as_str(), targets.as_slice()))
    }

    /// The union of the source's key and the realm's key, sorted and deduplicated.
    ///
    /// This is what a refusal reports, so an operator sees the authorization the config actually
    /// expressed rather than the one the caller hoped for.
    #[must_use]
    pub fn authorized_targets(&self, source: &str, realm: &str) -> Vec<&str> {
        let mut union: BTreeSet<&str> = BTreeSet::new();
        for key in [source, realm] {
            if let Some(targets) = self.entries.get(key) {
                union.extend(targets.iter().map(String::as_str));
            }
        }
        union.into_iter().collect()
    }

    /// Which key admits `target` for this source and realm, if either does.
    ///
    /// The union of the two keys' target lists is consulted; the target is admitted when it appears in
    /// it, or when the wildcard does.
    #[must_use]
    pub fn permits(&self, source: &str, realm: &str, target: &str) -> Option<Match> {
        let listed_by = |key: &str| {
            self.entries
                .get(key)
                .is_some_and(|targets| targets.iter().any(|entry| entry == target))
        };
        let wildcard_by = |key: &str| {
            self.entries
                .get(key)
                .is_some_and(|targets| targets.iter().any(|entry| entry == WILDCARD))
        };

        match (listed_by(source), listed_by(realm)) {
            (true, true) => Some(Match::Both),
            (true, false) => Some(Match::Network),
            (false, true) => Some(Match::Realm),
            (false, false) if wildcard_by(source) || wildcard_by(realm) => Some(Match::Wildcard),
            (false, false) => None,
        }
    }
}
