//! Reaction roll-up: the same counts and the same rendered line whatever the arrival order.
//!
//! ported: the chat-event test module::TestReactions. The reference counted correctly and printed by
//! arrival order, so `heart=2 rocket=1` and `rocket=1 heart=2` were both possible for one page; the
//! last test here is the deviation, recorded in the vectors with both lines.

use feed_normalize::{
    ChatEvent, Config, Post, Reaction, ReactionEvent, apply_reactions, chat, roll_up,
};

fn post(id: &str) -> Post {
    chat::parse_event(
        &ChatEvent {
            id: Some(id),
            kind: Some("note"),
            sender: Some("@alice:example.com"),
            timestamp_ms: Some(1),
            message_type: Some("text"),
            body: Some("a record"),
            ..ChatEvent::default()
        },
        "team-room",
        None,
        &config(),
    )
    .expect("a plain message maps")
}

/// A config with only the message kind declared: enough to map a record, and nothing else.
fn config() -> Config {
    let mut config = Config::empty();
    config.chat.message_kinds = vec!["note".to_owned()];
    config.chat.text_message_types = vec!["text".to_owned()];
    config
}

fn annotation<'a>(target: &'a str, key: &'a str) -> ReactionEvent<'a> {
    ReactionEvent {
        target: Some(target),
        key: Some(key),
        is_annotation: true,
    }
}

fn rendered(reactions: &[Reaction]) -> String {
    reactions
        .iter()
        .map(|reaction| format!("{}={}", reaction.key, reaction.count))
        .collect::<Vec<String>>()
        .join(" ")
}

#[test]
fn a_reaction_is_counted_on_its_target() {
    let mut records = vec![post("$post1"), post("$post2")];
    apply_reactions(
        &mut records,
        &[
            annotation("$post1", "heart"),
            annotation("$post1", "heart"),
            annotation("$post2", "rocket"),
        ],
    );
    assert_eq!(records[0].reaction_count("heart"), 2);
    assert_eq!(records[0].reaction_count("rocket"), 0);
    assert_eq!(records[1].reaction_count("rocket"), 1);
    assert_eq!(records[1].reaction_count("heart"), 0);
}

#[test]
fn two_arrivals_of_one_page_give_one_rendering() {
    let first = [
        annotation("$post1", "heart"),
        annotation("$post1", "heart"),
        annotation("$post1", "rocket"),
    ];
    let second = [
        annotation("$post1", "rocket"),
        annotation("$post1", "heart"),
        annotation("$post1", "heart"),
    ];

    let mut from_first = vec![post("$post1")];
    apply_reactions(&mut from_first, &first);
    let mut from_second = vec![post("$post1")];
    apply_reactions(&mut from_second, &second);

    assert_eq!(from_first[0].reactions, from_second[0].reactions);
    assert_eq!(from_first[0].render_reactions(), "heart=2 rocket=1");
    assert_eq!(from_second[0].render_reactions(), "heart=2 rocket=1");
    assert_eq!(
        from_first[0].render_reactions(),
        from_second[0].render_reactions(),
        "the same counts must print the same way, whatever order they arrived in"
    );
}

#[test]
fn keys_are_sorted_by_byte_order_not_by_first_arrival() {
    let mut records = vec![post("$post1")];
    apply_reactions(
        &mut records,
        &[
            annotation("$post1", "c"),
            annotation("$post1", "a"),
            annotation("$post1", "b"),
            annotation("$post1", "a"),
        ],
    );
    assert_eq!(rendered(&records[0].reactions), "a=2 b=1 c=1");
}

#[test]
fn a_duplicate_annotation_counts_twice() {
    // The reference counted events, and the shape has no sender to tell two of them apart by.
    let mut records = vec![post("$post1")];
    apply_reactions(
        &mut records,
        &[annotation("$post1", "heart"), annotation("$post1", "heart")],
    );
    assert_eq!(records[0].reaction_count("heart"), 2);
}

#[test]
fn anything_that_is_not_an_annotation_on_a_present_record_is_ignored() {
    let mut records = vec![post("$post1")];
    apply_reactions(
        &mut records,
        &[
            ReactionEvent {
                target: Some("$post1"),
                key: Some("heart"),
                is_annotation: false,
            },
            annotation("$missing", "heart"),
            annotation("$post1", ""),
            ReactionEvent {
                target: Some("$post1"),
                key: None,
                is_annotation: true,
            },
            ReactionEvent {
                target: None,
                key: Some("heart"),
                is_annotation: true,
            },
        ],
    );
    assert!(records[0].reactions.is_empty());
}

#[test]
fn a_roll_up_merges_with_what_a_record_already_carried() {
    let mut records = vec![post("$post1")];
    records[0].reactions = vec![
        Reaction {
            key: "zeta".to_owned(),
            count: 1,
        },
        Reaction {
            key: "heart".to_owned(),
            count: 3,
        },
    ];
    apply_reactions(&mut records, &[annotation("$post1", "heart")]);
    assert_eq!(rendered(&records[0].reactions), "heart=4 zeta=1");
}

#[test]
fn a_roll_up_without_records_still_answers_for_the_page() {
    let page = [
        annotation("$post1", "heart"),
        annotation("$post1", "rocket"),
        annotation("$post1", "heart"),
    ];
    assert_eq!(rendered(&roll_up(&page)), "heart=2 rocket=1");
    assert_eq!(rendered(&roll_up(&[])), "");
}

#[test]
fn a_favourite_and_a_reaction_roll_up_together() {
    // One source shape calls it a favourite and another a reaction; both arrive as an annotation with
    // a key, so one roll-up counts both and neither is privileged.
    let mut records = vec![post("$post1")];
    apply_reactions(
        &mut records,
        &[
            annotation("$post1", "favourite"),
            annotation("$post1", "rocket"),
        ],
    );
    assert_eq!(records[0].render_reactions(), "favourite=1 rocket=1");
}

#[test]
fn one_page_rolls_up_the_same_way_however_the_records_are_ordered() {
    let events = [
        annotation("$a", "heart"),
        annotation("$b", "rocket"),
        annotation("$a", "rocket"),
    ];
    let mut forward = vec![post("$a"), post("$b")];
    apply_reactions(&mut forward, &events);
    let mut backward = vec![post("$b"), post("$a")];
    apply_reactions(&mut backward, &events);
    let by_id = |records: &[Post], id: &str| {
        records
            .iter()
            .find(|record| record.id == id)
            .map(|record| record.render_reactions())
    };
    assert_eq!(by_id(&forward, "$a"), by_id(&backward, "$a"));
    assert_eq!(by_id(&forward, "$b"), by_id(&backward, "$b"));
    assert_eq!(by_id(&forward, "$a").as_deref(), Some("heart=1 rocket=1"));
}
