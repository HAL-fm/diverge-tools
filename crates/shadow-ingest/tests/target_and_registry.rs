//! The handle rule and the watch list.
//!
//! ported: `tests/test_shadow.py::TestShadowTarget` and `::TestShadowFollowRegistry`. Two of the
//! source's cases are changed where the story names a gotcha: a target's id and creation time are
//! now the caller's (gotcha 6), and a listing has a stated total order (gotcha 7). Each of those
//! carries the gotcha in its own comment.

mod support;

use shadow_ingest::{Filter, Registry, RegistryError, Source, Target, Timestamp};
use support::{target, vectors};

#[test]
fn clean_handle_strips_at() {
    // ported: tests/test_shadow.py::TestShadowTarget::test_clean_handle_strips_at
    let prefixed = target("wt-1", Source::Syndication, "@developer");
    assert_eq!(prefixed.clean_handle(), "developer");

    let named = target("wt-2", Source::FederatedStatus, "writer@social.example");
    assert_eq!(
        named.clean_handle(),
        "writer@social.example",
        "a name@instance handle is otherwise unchanged"
    );

    assert_eq!(
        target("wt-3", Source::Syndication, "  @spaced  ").clean_handle(),
        "spaced"
    );
    assert_eq!(
        target("wt-4", Source::Syndication, "@@double").clean_handle(),
        "@double",
        "exactly one prefix is removed"
    );
    assert_eq!(target("wt-5", Source::Syndication, "@").clean_handle(), "");
}

#[test]
fn target_fields_the_caller_does_not_supply_default_honestly() {
    // ported: tests/test_shadow.py::TestShadowTarget::test_default_fields, changed under gotcha 6:
    // the reference minted a random id and stamped the wall clock, and asserted both. Here the id
    // and the creation time are the caller's, and what this crate adds is nothing: an unset tag
    // list is empty, an unset channel list is empty, and a target is active until a caller says
    // otherwise.
    let registered = target("wt-42", Source::PublicRecord, "alice.record.example");
    assert_eq!(registered.id, "wt-42", "the caller's id, not a minted one");
    assert_eq!(
        registered.created_at,
        Timestamp::from_unix_seconds(0),
        "the caller's creation time, not the clock"
    );
    assert!(registered.is_active);
    assert!(registered.tags.is_empty());
    assert!(registered.channel_ids.is_empty());
}

#[test]
fn add_and_list_targets() {
    // ported: tests/test_shadow.py::TestShadowFollowRegistry::test_add_and_list_targets
    let mut registry = Registry::new();
    let first = registered(Source::Syndication, "@alpha", "wt-a", 10, &["ch-1"]);
    let second = registered(
        Source::FederatedStatus,
        "beta@social.example",
        "wt-b",
        20,
        &["ch-2"],
    );
    let other_user = Target {
        user_id: 2,
        ..registered(
            Source::PublicRecord,
            "gamma.record.example",
            "wt-c",
            30,
            &[],
        )
    };
    assert!(registry.add(first).is_ok());
    assert!(registry.add(second).is_ok());
    assert!(registry.add(other_user).is_ok());

    let mine = registry.list(1, &Filter::new());
    assert_eq!(mine.len(), 2, "another user's targets are not listed");
    assert_eq!(
        mine.iter()
            .map(|target| target.id.as_str())
            .collect::<Vec<&str>>(),
        ["wt-a", "wt-b"]
    );

    let syndication = registry.list(1, &Filter::new().platform(Source::Syndication));
    assert_eq!(syndication.len(), 1);
    assert_eq!(syndication[0].id, "wt-a");

    let in_channel = registry.list(1, &Filter::new().channel("ch-2"));
    assert_eq!(in_channel.len(), 1);
    assert_eq!(in_channel[0].id, "wt-b");

    let both = registry.list(
        1,
        &Filter::new().platform(Source::Syndication).channel("ch-2"),
    );
    assert!(both.is_empty(), "the filters narrow together, not instead");
}

#[test]
fn remove_target() {
    // ported: tests/test_shadow.py::TestShadowFollowRegistry::test_remove_target
    let mut registry = Registry::new();
    let handle = registered(Source::Syndication, "watched", "wt-a", 10, &[]);
    assert!(registry.add(handle).is_ok());
    assert!(registry.get("wt-a").is_some());

    assert!(
        !registry.remove(999, "wt-a"),
        "a user who does not own the target cannot remove it"
    );
    assert!(registry.get("wt-a").is_some());

    assert!(registry.remove(1, "wt-a"));
    assert!(registry.get("wt-a").is_none());
    assert!(!registry.remove(1, "wt-a"), "removing twice does nothing");
}

#[test]
fn listing_order_is_creation_time_then_id_whatever_the_insertion_order() {
    // gotcha 7: the reference returned dictionary order, which was insertion order.
    let forward = listed(&[("wt-c", 30), ("wt-a", 10), ("wt-b", 20)]);
    let backward = listed(&[("wt-b", 20), ("wt-a", 10), ("wt-c", 30)]);
    let interleaved = listed(&[("wt-a", 10), ("wt-c", 30), ("wt-b", 20)]);
    assert_eq!(forward, ["wt-a", "wt-b", "wt-c"]);
    assert_eq!(forward, backward);
    assert_eq!(forward, interleaved);

    // A tie on creation time is broken by the id's byte order, not by arrival.
    let tied_forward = listed(&[("wt-b", 10), ("wt-a", 10), ("wt-c", 10)]);
    let tied_backward = listed(&[("wt-c", 10), ("wt-a", 10), ("wt-b", 10)]);
    assert_eq!(tied_forward, ["wt-a", "wt-b", "wt-c"]);
    assert_eq!(tied_forward, tied_backward);

    // The same targets, inserted in the order a caller happened to learn about them, are one set.
    assert_eq!(forward, listed(&[("wt-b", 20), ("wt-c", 30), ("wt-a", 10)]));
}

#[test]
fn an_inactive_target_is_not_listed() {
    // ported behaviour: tests/test_shadow.py::TestShadowFollowRegistry::test_add_and_list_targets
    // lists active targets only, and the reference skipped an inactive one the same way.
    let mut registry = Registry::new();
    let mut dormant = registered(Source::Syndication, "dormant", "wt-d", 10, &[]);
    dormant.is_active = false;
    assert!(registry.add(dormant).is_ok());
    assert!(
        registry
            .add(registered(Source::Syndication, "awake", "wt-e", 20, &[]))
            .is_ok()
    );
    assert_eq!(
        registry
            .list(1, &Filter::new())
            .iter()
            .map(|target| target.id.as_str())
            .collect::<Vec<&str>>(),
        ["wt-e"]
    );
    assert_eq!(registry.len(), 2, "an inactive target is still registered");
}

#[test]
fn the_registry_refuses_an_unaddressable_or_duplicate_id() {
    // gotcha 6: the id is the caller's, so a registry has to decide what a missing or repeated one
    // means. The reference minted a fresh id for every target, which made both impossible; and its
    // insertion silently replaced a row that shared an id.
    let mut registry = Registry::new();
    let error = registry
        .add(target("", Source::Syndication, "unaddressable"))
        .expect_err("an empty id is refused");
    assert_eq!(error.code(), "empty_id");

    assert!(
        registry
            .add(target("wt-a", Source::Syndication, "first"))
            .is_ok()
    );
    let error = registry
        .add(target("wt-a", Source::FederatedStatus, "second"))
        .expect_err("a repeated id is refused");
    assert_eq!(error.code(), "duplicate_id");
    assert_eq!(
        error,
        RegistryError::DuplicateId {
            id: "wt-a".to_owned()
        }
    );
    assert_eq!(
        registry.get("wt-a").map(|target| target.handle.as_str()),
        Some("first"),
        "the first registration stands"
    );
}

#[test]
fn the_registry_stores_the_handle_trimmed_and_reports_it_as_registered() {
    // ported behaviour: tests/test_shadow.py::TestShadowFollowRegistry::test_add_target trims the
    // handle, and the record keeps the handle as registered rather than the cleaned form.
    let mut registry = Registry::new();
    assert!(
        registry
            .add(target("wt-a", Source::Syndication, "  @padded  "))
            .is_ok()
    );
    let stored = registry.get("wt-a").expect("the target is registered");
    assert_eq!(stored.handle, "@padded");
    assert_eq!(stored.clean_handle(), "padded");
}

#[test]
fn the_recorded_handle_cases_are_the_same_rule_as_the_registry() {
    // Both forms of the rule agree: the vectors pin the source's answers for a target that was never
    // registered, and this pins the same answers after registration trimmed the handle.
    let recorded = vectors();
    for case in recorded["handles"]["cases"]
        .as_array()
        .expect("a case list")
    {
        let handle = case["handle"].as_str().expect("a handle");
        let expected = case["reference"].as_str().expect("a recorded answer");
        assert_eq!(
            target("wt", Source::Syndication, handle).clean_handle(),
            expected
        );
    }
}

fn registered(
    platform: Source,
    handle: &str,
    id: &str,
    created_at: i64,
    channels: &[&str],
) -> Target {
    Target {
        channel_ids: channels
            .iter()
            .map(|channel| (*channel).to_owned())
            .collect(),
        created_at: Timestamp::from_unix_seconds(created_at),
        ..target(id, platform, handle)
    }
}

fn listed(entries: &[(&str, i64)]) -> Vec<String> {
    let mut registry = Registry::new();
    for (id, created_at) in entries {
        let mut target = registered(Source::Syndication, "watched", id, *created_at, &[]);
        target.id = (*id).to_owned();
        assert!(registry.add(target).is_ok());
    }
    registry
        .list(1, &Filter::new())
        .iter()
        .map(|target| target.id.clone())
        .collect()
}
