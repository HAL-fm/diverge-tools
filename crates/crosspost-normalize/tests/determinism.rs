//! Determinism: one submission, one table, the same payloads whatever order the table was in.
//!
//! Every test here builds the same set twice, in two orders, and asserts that the two answers are
//! equal and render to identical bytes. An answer that moved when an operator reordered a
//! configuration file would not be an answer.

use naming_profile::Profile;
use post_model::{Contract, Post, PostKind, Rules, Submission};

use crosspost_normalize::{
    Capability, CapabilitySource, Dispatch, Error, MemoryCapabilities, Normalizer, Payload,
    Requirement, Table,
};

const AT: &str = "2026-12-26T10:00:00Z";
const NEWS: &str = "urn:example:chat.example:channel:news";
const FEED: &str = "urn:example:feed.example:timeline:main";
const MIRROR: &str = "urn:example:mirror.example:channel:archive";
const LOUD: &str = "urn:example:social.example:timeline:loud";

fn normalizer() -> Normalizer {
    Normalizer::for_estate("example").expect("the default profile declares subject")
}

fn rules() -> Rules {
    Rules::new(
        Profile::default_profile_for_estate("example").expect("an estate name"),
        Contract::default(),
    )
    .expect("the default profile declares subject")
}

fn post() -> Post {
    Post::new(
        &rules(),
        "forum.example",
        "abc123",
        PostKind::Announcement,
        "A body long enough to be cut by the tightest target in the table.",
        AT,
    )
    .expect("a well-formed post")
}

fn submission() -> Submission {
    Submission::new(&rules(), post(), Vec::new()).expect("a submission with no outcomes yet")
}

/// Four targets with four different rules, each listed once.
fn entries() -> Vec<Capability> {
    vec![
        Capability::new(NEWS).limited_to(24).truncating("..."),
        Capability::new(FEED).requiring(Requirement::Title),
        Capability::new(MIRROR).read_only(),
        Capability::new(LOUD).limited_to(9),
    ]
}

fn table_in(order: &[usize]) -> Table {
    let all = entries();
    let entries: Vec<Capability> = order.iter().map(|index| all[*index].clone()).collect();
    Table::new(entries, &normalizer()).expect("a valid table")
}

/// The rendered payload for a target, or the word the refusal codes to.
fn rendered_for(dispatch: &Dispatch, target: &str) -> String {
    match dispatch.plan(target) {
        Some(plan) => match plan.payload() {
            Some(payload) => payload.render(),
            None => plan
                .refusal()
                .expect("a plan is a payload or a refusal")
                .code()
                .to_owned(),
        },
        None => panic!("the table named {target}"),
    }
}

#[test]
fn the_same_table_in_any_order_plans_identically() {
    let forward = table_in(&[0, 1, 2, 3]);
    let backward = table_in(&[3, 2, 1, 0]);
    let scrambled = table_in(&[2, 0, 3, 1]);
    assert_eq!(forward, backward);
    assert_eq!(forward, scrambled);

    let source = submission();
    let first = forward.plan(&source).expect("a plan");
    let second = backward.plan(&source).expect("a plan");
    let third = scrambled.plan(&source).expect("a plan");

    assert_eq!(first, second);
    assert_eq!(first, third);
    assert_eq!(first.render(), second.render());
    assert_eq!(first.render(), third.render());
    for target in [NEWS, FEED, MIRROR, LOUD] {
        assert_eq!(
            rendered_for(&first, target),
            rendered_for(&second, target),
            "the payload bytes for {target} must not depend on table order"
        );
        assert_eq!(rendered_for(&first, target), rendered_for(&third, target));
    }

    // The plan is non-trivial: some targets are ready and some are refused.
    assert_eq!(first.len(), 4);
    assert_eq!(first.ready_count(), 1);
    assert_eq!(first.refused_count(), 3);
    assert!(!first.is_complete());
}

#[test]
fn a_source_in_any_order_builds_the_same_table() {
    let all = entries();
    let mut forward = MemoryCapabilities::new();
    for capability in &all {
        forward.insert(capability.clone());
    }
    let mut backward = MemoryCapabilities::new();
    for capability in all.iter().rev() {
        backward.insert(capability.clone());
    }

    let normalizer = normalizer();
    let first = normalizer.table_from_source(&forward).expect("a table");
    let second = normalizer.table_from_source(&backward).expect("a table");
    assert_eq!(first, second);
    assert_eq!(forward.entries().expect("it answers"), all);

    let source = submission();
    assert_eq!(
        first.plan(&source).expect("a plan").render(),
        second.plan(&source).expect("a plan").render()
    );
}

#[test]
fn two_runs_of_one_table_produce_identical_bytes() {
    let table = table_in(&[1, 3, 0, 2]);
    let source = submission();
    let first = table.plan(&source).expect("a plan");
    let second = table.plan(&source).expect("a plan");
    assert_eq!(first, second);
    assert_eq!(first.render(), second.render());
    let payloads: Vec<&Payload> = first.payloads();
    let again: Vec<&Payload> = second.payloads();
    let rendered: Vec<String> = payloads.iter().map(|payload| payload.render()).collect();
    let rendered_again: Vec<String> = again.iter().map(|payload| payload.render()).collect();
    assert_eq!(rendered, rendered_again);
    assert!(rendered.iter().all(|text| !text.is_empty()));
}

#[test]
fn a_defective_table_reports_the_same_defect_in_any_order() {
    let normalizer = normalizer();
    let twice = [
        vec![Capability::new(NEWS), Capability::new(NEWS).limited_to(40)],
        vec![Capability::new(NEWS).limited_to(40), Capability::new(NEWS)],
    ];
    let mut seen: Vec<Error> = Vec::new();
    for entries in twice {
        seen.push(Table::new(entries, &normalizer).expect_err("one target, two rules"));
    }
    assert_eq!(seen[0], Error::DuplicateTarget(NEWS.to_owned()));
    assert_eq!(seen[0], seen[1]);

    // Two different defects, supplied in two orders: the blank target is reported both times
    // because entries are ordered by target before any of them is checked.
    let blank_then_broken = vec![Capability::new(" "), Capability::new(NEWS).limited_to(0)];
    let broken_then_blank = vec![Capability::new(NEWS).limited_to(0), Capability::new(" ")];
    let first = Table::new(blank_then_broken, &normalizer).expect_err("a defect");
    let second = Table::new(broken_then_blank, &normalizer).expect_err("a defect");
    assert_eq!(first, second);
    assert_eq!(first, Error::MissingField("target"));
}
