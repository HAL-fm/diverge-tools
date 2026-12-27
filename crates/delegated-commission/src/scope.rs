//! What a commission reaches: collections and items directly, groups only through membership.
//!
//! A scope is data the ledger row carries. It names collections, item identifiers and groups, or it
//! declares the wildcard `*`, which covers everything.
//!
//! # It defaults to nothing
//!
//! The reference treated an empty scope as covering every object: a missing scope, `{}`, three empty
//! lists, or an object whose only keys were unrelated all returned "covered". That is gotcha 1, and
//! this crate inverts it. A scope covers an object only when it names it - or when it declares `*`.
//! An operator who wants everything writes `*`, and that decision is visible in the row.
//!
//! # A group is not reached by naming it
//!
//! A group is satisfied only when the person holds the group, checked against the membership path
//! the deployment uses. A scope string that names a group cannot grant group-wide authority by
//! itself: the identity plane is what says the person is in the group. The path is built from
//! [`GroupVocabulary`], whose default is the generic `/groups/factions/` and whose value a
//! deployment sets for itself.
//!
//! # Identifier kinds do not mix
//!
//! An item identifier is an integer. A collection is named by text. A row whose item list held the
//! text `"7"` named a collection called `7`, not item 7, and this crate keeps them apart by type.
//! Wildcards are the one exception the reference had, and they keep it: a wildcard in any of the
//! three lists covers every object, whatever kind the object is.

use std::collections::BTreeSet;

use crate::keys::ConfigError;

/// An object a decision is about.
///
/// Every field is optional because an act names as much of an object as it needs: a review names no
/// object at all, a publication names an item and the collection it sits in and any group it is
/// filed under. All three are compared; the scope covers the object when any of them matches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ObjectRef<'a> {
    /// The item, as an integer identifier.
    pub item: Option<i64>,
    /// The collection the item belongs to, by name.
    pub collection: Option<&'a str>,
    /// The group the object is filed under, by name.
    pub group: Option<&'a str>,
}

impl<'a> ObjectRef<'a> {
    /// An object with no identifier at all.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            item: None,
            collection: None,
            group: None,
        }
    }

    /// Name the item.
    #[must_use]
    pub const fn at_item(mut self, item: i64) -> Self {
        self.item = Some(item);
        self
    }

    /// Name the collection.
    #[must_use]
    pub const fn in_collection(mut self, collection: &'a str) -> Self {
        self.collection = Some(collection);
        self
    }

    /// Name the group.
    #[must_use]
    pub const fn in_group(mut self, group: &'a str) -> Self {
        self.group = Some(group);
        self
    }
}

/// The item identifiers a scope names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ItemScope {
    /// No item is named.
    #[default]
    Nothing,
    /// The item wildcard is declared.
    Every,
    /// Exactly these item identifiers.
    Only(BTreeSet<i64>),
}

impl ItemScope {
    /// Name exactly these identifiers.
    #[must_use]
    pub fn only(ids: impl IntoIterator<Item = i64>) -> Self {
        Self::Only(ids.into_iter().collect())
    }
}

/// What a commission reaches.
///
/// Construct one with [`Scope::nothing`], [`Scope::everything`] or [`Scope::from_parts`]. The
/// default is [`Scope::nothing`]: a row that forgot its scope reaches nothing, not everything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scope {
    all: bool,
    collections: BTreeSet<String>,
    items: ItemScope,
    groups: BTreeSet<String>,
}

impl Scope {
    /// A scope that covers nothing.
    #[must_use]
    pub const fn nothing() -> Self {
        Self {
            all: false,
            collections: BTreeSet::new(),
            items: ItemScope::Nothing,
            groups: BTreeSet::new(),
        }
    }

    /// A scope that covers everything by declaring the wildcard.
    #[must_use]
    pub const fn everything() -> Self {
        Self {
            all: true,
            collections: BTreeSet::new(),
            items: ItemScope::Nothing,
            groups: BTreeSet::new(),
        }
    }

    /// Build a scope from the three lists.
    ///
    /// A `*` in either text list declares the wildcard and covers everything. Text lists are sets,
    /// so a duplicate name is the same name. Unrelated keys are not accepted at all: the adapter
    /// maps the row's JSON into these three lists, and a key it does not recognise contributes
    /// nothing, which leaves the scope as empty as it started.
    #[must_use]
    pub fn from_parts<C, S, G, T>(collections: C, items: ItemScope, groups: G) -> Self
    where
        C: IntoIterator<Item = S>,
        S: Into<String>,
        G: IntoIterator<Item = T>,
        T: Into<String>,
    {
        let mut scope = Self::nothing();
        for collection in collections {
            let collection = collection.into();
            if collection == "*" {
                scope.all = true;
            } else {
                scope.collections.insert(collection);
            }
        }
        for group in groups {
            let group = group.into();
            if group == "*" {
                scope.all = true;
            } else {
                scope.groups.insert(group);
            }
        }
        if matches!(items, ItemScope::Every) {
            scope.all = true;
        }
        scope.items = items;
        scope
    }

    /// Whether this scope declares the wildcard.
    #[must_use]
    pub const fn is_everything(&self) -> bool {
        self.all
    }

    /// Whether this scope names anything or declares the wildcard.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.all
            && self.collections.is_empty()
            && self.groups.is_empty()
            && matches!(self.items, ItemScope::Nothing)
    }

    /// Whether the scope reaches the object, given the membership paths the person holds.
    ///
    /// `held` is a list of membership paths, not group names: the path
    /// [`GroupVocabulary::member_path`] builds for the object's group must be in it.
    #[must_use]
    pub fn covers(
        &self,
        object: &ObjectRef<'_>,
        held: &[String],
        vocabulary: &GroupVocabulary,
    ) -> bool {
        if self.all {
            return true;
        }
        if let Some(collection) = object.collection
            && self.collections.contains(collection)
        {
            return true;
        }
        if let Some(item) = object.item
            && self.item_covers(item)
        {
            return true;
        }
        if let Some(group) = object.group
            && self.groups.contains(group)
        {
            let path = vocabulary.member_path(group);
            if held.iter().any(|held| held == &path) {
                return true;
            }
        }
        false
    }

    /// Whether deciding [`Scope::covers`] for this object needs the person's group membership.
    ///
    /// Only a scope that names a group, against an object that has one, can need the membership
    /// source. A caller asks for membership only when nothing else has covered the object: a
    /// collection or item term that already matches settles the question, and an unavailable
    /// membership source is then never a refusal for a question the answer did not depend on.
    #[must_use]
    pub fn requires_membership(&self, object: &ObjectRef<'_>) -> bool {
        !self.all && object.group.is_some() && !self.groups.is_empty()
    }

    fn item_covers(&self, item: i64) -> bool {
        match &self.items {
            ItemScope::Nothing => false,
            ItemScope::Every => true,
            ItemScope::Only(ids) => ids.contains(&item),
        }
    }
}

/// The path a person's group membership lives at, in the deployment's own vocabulary.
///
/// The reference built `/groups/factions/<group>` from a deployment constant. Both halves are the
/// operator's: this crate's default is the generic `/groups/factions/`, and a deployment with a
/// different layout passes its own prefix. The prefix is normalised to end in `/`, so a caller
/// that supplies `/teams` gets `/teams/<group>` rather than `/teams<group>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupVocabulary {
    prefix: String,
}

impl GroupVocabulary {
    /// The generic default: `/groups/factions/`.
    pub const DEFAULT_PREFIX: &'static str = "/groups/factions/";

    /// Build a vocabulary with a prefix of the caller's choosing.
    ///
    /// # Errors
    ///
    /// [`ConfigError::GroupPrefixEmpty`] when the prefix is empty. An empty prefix makes a bare
    /// group name indistinguishable from a membership path, which is the confusion the path exists
    /// to prevent.
    pub fn new(prefix: impl Into<String>) -> Result<Self, ConfigError> {
        let mut prefix = prefix.into();
        if prefix.is_empty() {
            return Err(ConfigError::GroupPrefixEmpty);
        }
        if !prefix.ends_with('/') {
            prefix.push('/');
        }
        Ok(Self { prefix })
    }

    /// The prefix, ending in `/`.
    #[must_use]
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The membership path for a group.
    #[must_use]
    pub fn member_path(&self, group: &str) -> String {
        let mut path = String::with_capacity(self.prefix.len().saturating_add(group.len()));
        path.push_str(&self.prefix);
        path.push_str(group);
        path
    }
}

impl Default for GroupVocabulary {
    fn default() -> Self {
        Self {
            prefix: Self::DEFAULT_PREFIX.to_owned(),
        }
    }
}
