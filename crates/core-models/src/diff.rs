//! What changed between the previous content of a state event and its content.

use crate::node::SPEC_FIELD;
use crate::value::{Map, Value};

/// A state transition, classified.
///
/// `StateTransitionDiff` (models.py L356-419). One of created, deleted or updated, or none of them;
/// the names that were added, modified and removed; and two flags the reference reports separately
/// because a handler usually cares about exactly those two fields.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StateTransitionDiff {
    /// The content appeared where there was none.
    pub is_created: bool,
    /// The content changed.
    pub is_updated: bool,
    /// The content went away.
    pub is_deleted: bool,
    /// The names present in the new content and not in the old, in the order the new content
    /// carries them.
    pub added_keys: Vec<String>,
    /// The names present in both whose values differ, sorted.
    pub modified_keys: Vec<String>,
    /// The names present in the old content and not in the new, in the order the old content
    /// carries them.
    pub removed_keys: Vec<String>,
    /// The specification changed, judged on the top-level value.
    pub spec_changed: bool,
    /// The signature changed, judged on the top-level value.
    pub signature_changed: bool,
}

impl StateTransitionDiff {
    /// A diff that says nothing happened.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// Classify the transition from `previous` to `current`.
    ///
    /// Four measured rules, all the reference's:
    ///
    /// 1. **Added and removed names keep input order**, because the reference takes them from
    ///    `list(dict.keys())` (models.py L380-392). A set-like answer would be tidier and would not
    ///    be this port; `modified` is sorted, because the reference sorts it (L400-404).
    /// 2. **A boolean and an integer are a change here**: `{"a": 1}` to `{"a": true}` has
    ///    `is_updated == true`, because [`Value`] compares by type and a boolean equals only a
    ///    boolean. The reference calls it no change, because Python compares `True == 1`
    ///    (gotcha 10); that answer is pinned beside the port's in the test. Numeric forms still
    ///    compare equal, so `1` to `1.0` is not a change. The comparison lives in [`Value`]'s
    ///    equality, not here, so every comparison in the record agrees.
    /// 3. **The two flags read the top-level name through `dict.get`**, so a name that is absent and
    ///    a name that holds `null` are the same answer (`prev.get("spec")`, L406-407).
    /// 4. An empty content on both sides is no change at all, not a delete.
    #[must_use]
    pub fn compute(previous: Option<&Map>, current: Option<&Map>) -> Self {
        let empty = Map::new();
        let previous = match previous {
            Some(map) => map,
            None => &empty,
        };
        let current = match current {
            Some(map) => map,
            None => &empty,
        };

        if previous.is_empty() && !current.is_empty() {
            return Self {
                is_created: true,
                added_keys: current.names().map(str::to_string).collect(),
                spec_changed: current.contains(SPEC_FIELD),
                signature_changed: current.contains(crate::node::SIGNATURE_FIELD),
                ..Self::none()
            };
        }
        if !previous.is_empty() && current.is_empty() {
            return Self {
                is_deleted: true,
                removed_keys: previous.names().map(str::to_string).collect(),
                spec_changed: previous.contains(SPEC_FIELD),
                signature_changed: previous.contains(crate::node::SIGNATURE_FIELD),
                ..Self::none()
            };
        }
        if previous.is_empty() && current.is_empty() {
            return Self::none();
        }

        let mut added: Vec<String> = Vec::new();
        for name in current.names() {
            if !previous.contains(name) {
                added.push(name.to_string());
            }
        }
        added.sort();

        let mut removed: Vec<String> = Vec::new();
        for name in previous.names() {
            if !current.contains(name) {
                removed.push(name.to_string());
            }
        }
        removed.sort();

        let mut modified: Vec<String> = Vec::new();
        for (name, value) in previous.iter() {
            if let Some(other) = current.get(name)
                && value != other
            {
                modified.push(name.to_string());
            }
        }
        modified.sort();

        let is_updated = !added.is_empty() || !removed.is_empty() || !modified.is_empty();
        Self {
            is_created: false,
            is_updated,
            is_deleted: false,
            added_keys: added,
            modified_keys: modified,
            removed_keys: removed,
            spec_changed: field(previous, SPEC_FIELD) != field(current, SPEC_FIELD),
            signature_changed: field(previous, crate::node::SIGNATURE_FIELD)
                != field(current, crate::node::SIGNATURE_FIELD),
        }
    }
}

/// A top-level name read as `dict.get` reads it: an absent name and a name holding `null` are both
/// nothing.
fn field<'a>(map: &'a Map, name: &str) -> Option<&'a Value> {
    map.get(name).filter(|value| !matches!(value, Value::Null))
}
