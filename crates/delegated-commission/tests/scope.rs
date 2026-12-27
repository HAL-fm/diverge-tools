//! The scope table, row for row.
//!
//! The reference's `_scope_covers` is pinned here as data: each row states the scope, the object, the
//! membership the person holds and the answer. Rows marked "deviation" are the ones the reference
//! answered `true` for and this crate answers `false` for, on purpose: an empty scope means nothing.

mod support;

use delegated_commission::{ConfigError, GroupVocabulary, ItemScope, ObjectRef, Scope};

fn nothing() -> Scope {
    Scope::from_parts(
        Vec::<String>::new(),
        ItemScope::Nothing,
        Vec::<String>::new(),
    )
}

fn paths(entries: &[&str]) -> Vec<String> {
    entries.iter().map(|entry| (*entry).to_owned()).collect()
}

#[test]
fn the_reference_scope_table() {
    let vocabulary = GroupVocabulary::default();
    let no_groups = paths(&[]);
    let red = paths(&["/groups/factions/red"]);
    let blue = paths(&["/groups/factions/blue"]);
    let item_one = ObjectRef::empty().at_item(1).in_collection("s");
    let other = ObjectRef::empty().in_collection("other");

    // gotcha 1, deviation: the reference returned true for a missing scope. Nothing is not
    // everything here.
    assert!(!nothing().covers(&item_one, &no_groups, &vocabulary));

    // gotcha 1, deviation: three empty lists covered every object in the reference.
    let empty_lists = Scope::from_parts(
        Vec::<String>::new(),
        ItemScope::Nothing,
        Vec::<String>::new(),
    );
    assert!(!empty_lists.covers(&item_one, &no_groups, &vocabulary));

    // gotcha 1, deviation: a scope holding only unrelated keys covered everything in the
    // reference. The adapter drops a key it does not know, which leaves an empty scope.
    assert!(!nothing().covers(&other, &no_groups, &vocabulary));

    // A wildcard in the collection list covers any object.
    let collections_any = Scope::from_parts(["*"], ItemScope::Nothing, Vec::<String>::new());
    assert!(collections_any.covers(&other, &no_groups, &vocabulary));

    // A wildcard in the item list covers any object, including an item.
    let items_any = Scope::from_parts(Vec::<String>::new(), ItemScope::Every, Vec::<String>::new());
    assert!(items_any.covers(&ObjectRef::empty().at_item(99), &no_groups, &vocabulary));

    // A named collection covers its objects and nothing else.
    let films = Scope::from_parts(["films"], ItemScope::Nothing, Vec::<String>::new());
    assert!(films.covers(
        &ObjectRef::empty().in_collection("films"),
        &no_groups,
        &vocabulary
    ));
    assert!(!films.covers(&other, &no_groups, &vocabulary));

    // An integer item is covered by its integer identifier.
    let item_seven = Scope::from_parts(
        Vec::<String>::new(),
        ItemScope::only([7]),
        Vec::<String>::new(),
    );
    assert!(item_seven.covers(&ObjectRef::empty().at_item(7), &no_groups, &vocabulary));

    // The text "7" is a collection named 7, not item 7.
    let text_seven = Scope::from_parts(["7"], ItemScope::Nothing, Vec::<String>::new());
    assert!(!text_seven.covers(&ObjectRef::empty().at_item(7), &no_groups, &vocabulary));
    assert!(text_seven.covers(
        &ObjectRef::empty().in_collection("7"),
        &no_groups,
        &vocabulary
    ));

    // A group is covered only when the object names it and the person holds its membership path.
    let red_scope = Scope::from_parts(Vec::<String>::new(), ItemScope::Nothing, ["red"]);
    assert!(red_scope.covers(&ObjectRef::empty().in_group("red"), &red, &vocabulary));
    assert!(!red_scope.covers(&ObjectRef::empty().in_group("red"), &no_groups, &vocabulary));
    assert!(!red_scope.covers(&ObjectRef::empty().in_group("red"), &blue, &vocabulary));
    assert!(!red_scope.covers(&ObjectRef::empty().in_group("blue"), &red, &vocabulary));

    // A wildcard in the group list covers even an object that names no group.
    let groups_any = Scope::from_parts(Vec::<String>::new(), ItemScope::Nothing, ["*"]);
    assert!(groups_any.covers(&ObjectRef::empty(), &no_groups, &vocabulary));

    // A named group does not cover an object that names no group.
    assert!(!red_scope.covers(&ObjectRef::empty(), &red, &vocabulary));

    // A bare group name is not a membership path.
    assert!(!red_scope.covers(
        &ObjectRef::empty().in_group("red"),
        &paths(&["red"]),
        &vocabulary
    ));
}

#[test]
fn the_default_scope_covers_nothing() {
    assert!(Scope::default().is_empty());
    assert!(!Scope::default().is_everything());
    assert!(Scope::nothing().is_empty());
    assert!(Scope::everything().is_everything());
    assert!(!Scope::everything().is_empty());
}

#[test]
fn membership_is_needed_only_for_a_group_the_scope_names() {
    let group_object = ObjectRef::empty().in_group("red");
    let named = Scope::from_parts(Vec::<String>::new(), ItemScope::Nothing, ["red"]);
    assert!(named.requires_membership(&group_object));
    assert!(!named.requires_membership(&ObjectRef::empty().in_collection("red")));
    assert!(!Scope::everything().requires_membership(&group_object));
    assert!(!nothing().requires_membership(&group_object));
}

#[test]
fn the_membership_path_is_the_deployments_choice() {
    let default = GroupVocabulary::default();
    assert_eq!(default.prefix(), "/groups/factions/");
    assert_eq!(default.member_path("red"), "/groups/factions/red");
    let teams = GroupVocabulary::new("/teams").expect("a prefix");
    assert_eq!(teams.member_path("red"), "/teams/red");
    let trailing = GroupVocabulary::new("/teams/").expect("a prefix");
    assert_eq!(trailing.member_path("red"), "/teams/red");
    assert_eq!(
        GroupVocabulary::new("").unwrap_err(),
        ConfigError::GroupPrefixEmpty
    );
}
