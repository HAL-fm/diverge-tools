//! Plays and playbooks: compositions checked before they exist.

use request_play::{Play, PlayError, Playbook, Role, RoleId, Step};

/// An identifier in the default namespace, for tests only.
fn id(role_name: &str, local: &str) -> RoleId {
    let role = Role::in_default_namespace(role_name).expect("test role is a segment");
    RoleId::new(role, local).expect("test local name is a segment")
}

/// A step with no dependencies.
fn step(local: &str) -> Step {
    Step::new(id("step", local))
}

/// A play made of `steps`.
fn play(local: &str, steps: Vec<Step>) -> Result<Play, PlayError> {
    Play::build(id("procedure", local), "a declared play", steps)
}

/// The refusal code of a failed play.
fn play_code(steps: Vec<Step>) -> &'static str {
    match play("p-1", steps) {
        Ok(_) => "built",
        Err(error) => error.code(),
    }
}

#[test]
fn a_play_orders_its_steps_by_declared_dependency() {
    let built = play(
        "p-1",
        vec![
            step("gather").after(id("step", "plan")),
            step("plan").after(id("step", "read")),
            step("read"),
        ],
    )
    .expect("the dependencies are a chain");
    let order: Vec<String> = built
        .steps_in_order()
        .map(|step| step.id().local().to_owned())
        .collect();
    assert_eq!(order, vec!["read", "plan", "gather"]);
    assert_eq!(built.steps().len(), 3);
    assert_eq!(built.title(), "a declared play");
    assert_eq!(built.id().text(), "diverge:procedure:p-1");
}

#[test]
fn the_order_does_not_depend_on_the_order_steps_were_supplied_in() {
    let forwards = play(
        "p-1",
        vec![step("analyse"), step("collect"), step("publish")],
    )
    .expect("three independent steps");
    let backwards = play(
        "p-1",
        vec![step("publish"), step("collect"), step("analyse")],
    )
    .expect("three independent steps");
    let first: Vec<String> = forwards
        .steps_in_order()
        .map(|step| step.id().local().to_owned())
        .collect();
    let second: Vec<String> = backwards
        .steps_in_order()
        .map(|step| step.id().local().to_owned())
        .collect();
    assert_eq!(first, vec!["analyse", "collect", "publish"]);
    assert_eq!(first, second);
}

#[test]
fn a_step_that_needs_the_same_step_twice_needs_it_once() {
    let built = play(
        "p-1",
        vec![
            step("read"),
            step("write")
                .after(id("step", "read"))
                .after(id("step", "read")),
        ],
    )
    .expect("a repeated dependency is one dependency");
    let order: Vec<String> = built
        .steps_in_order()
        .map(|step| step.id().local().to_owned())
        .collect();
    assert_eq!(order, vec!["read", "write"]);
    assert_eq!(
        built
            .step(&id("step", "write"))
            .expect("the step is declared")
            .needs()
            .len(),
        2
    );
}

#[test]
fn a_play_with_no_steps_is_refused() {
    assert_eq!(play_code(Vec::new()), "empty_play");
}

#[test]
fn a_play_with_a_blank_title_is_refused() {
    match Play::build(id("procedure", "p-1"), "  ", vec![step("read")]) {
        Err(error) => assert_eq!(error.code(), "empty_title"),
        Ok(_) => panic!("a play with no title was built"),
    }
}

#[test]
fn a_play_that_declares_one_step_twice_is_refused() {
    match play("p-1", vec![step("read"), step("read")]) {
        Err(error) => {
            assert_eq!(error.code(), "duplicate_step");
            assert_eq!(
                error,
                PlayError::DuplicateStep {
                    play: "diverge:procedure:p-1".to_owned(),
                    step: "diverge:step:read".to_owned(),
                }
            );
        }
        Ok(_) => panic!("a play with a duplicated step was built"),
    }
}

#[test]
fn a_play_that_names_a_step_it_does_not_declare_is_refused() {
    match play("p-1", vec![step("read").after(id("step", "plan"))]) {
        Err(error) => {
            assert_eq!(error.code(), "undeclared_step");
            assert!(
                error.to_string().contains("diverge:step:plan"),
                "the refusal names the step that is missing: {error}"
            );
        }
        Ok(_) => panic!("a play naming an undeclared step was built"),
    }
}

#[test]
fn a_step_that_needs_itself_is_refused() {
    match play("p-1", vec![step("read").after(id("step", "read"))]) {
        Err(error) => assert_eq!(error.code(), "self_referencing_step"),
        Ok(_) => panic!("a step that needs itself was built"),
    }
}

#[test]
fn a_step_that_delegates_to_its_own_play_is_refused() {
    match play("p-1", vec![step("read").playing(id("procedure", "p-1"))]) {
        Err(error) => assert_eq!(error.code(), "self_referencing_play"),
        Ok(_) => panic!("a play that delegates to itself was built"),
    }
}

#[test]
fn a_cycle_among_a_plays_steps_is_refused() {
    let cyclic = vec![
        step("read").after(id("step", "publish")),
        step("plan").after(id("step", "read")),
        step("publish").after(id("step", "plan")),
    ];
    match play("p-1", cyclic) {
        Err(error) => {
            assert_eq!(error.code(), "step_cycle");
            assert!(
                error.to_string().contains("never becomes ready"),
                "the refusal says the play cannot be ordered: {error}"
            );
        }
        Ok(_) => panic!("a play whose steps form a cycle was built"),
    }
}

#[test]
fn a_book_of_plays_is_built_and_looked_up_by_identifier() {
    let delegating = Play::build(
        id("procedure", "outer"),
        "the outer play",
        vec![
            step("start"),
            step("delegate")
                .after(id("step", "start"))
                .playing(id("procedure", "inner")),
        ],
    )
    .expect("the outer play is well formed");
    let inner = play("inner", vec![step("read")]).expect("the inner play is well formed");
    let book = Playbook::new(vec![delegating, inner]).expect("the delegations are inside the book");
    assert_eq!(book.plays().len(), 2);
    assert!(book.contains(&id("procedure", "inner")));
    assert!(!book.contains(&id("procedure", "missing")));
    assert_eq!(
        book.play(&id("procedure", "inner"))
            .expect("the inner play is in the book")
            .id()
            .local(),
        "inner"
    );
}

#[test]
fn a_book_that_delegates_outside_itself_is_refused() {
    let delegating = play(
        "outer",
        vec![step("delegate").playing(id("procedure", "elsewhere"))],
    )
    .expect("a single play may name a play it does not hold");
    match Playbook::new(vec![delegating]) {
        Err(error) => {
            assert_eq!(error.code(), "undeclared_play");
            assert!(
                error.to_string().contains("diverge:procedure:elsewhere"),
                "the refusal names the play that is missing: {error}"
            );
        }
        Ok(_) => panic!("a book delegating outside itself was built"),
    }
}

#[test]
fn a_book_whose_plays_delegate_in_a_circle_is_refused() {
    let first = play("first", vec![step("a").playing(id("procedure", "second"))])
        .expect("the first play is well formed");
    let second = play("second", vec![step("b").playing(id("procedure", "first"))])
        .expect("the second play is well formed");
    match Playbook::new(vec![first, second]) {
        Err(error) => assert_eq!(error.code(), "play_cycle"),
        Ok(_) => panic!("a book whose plays delegate in a circle was built"),
    }
}

#[test]
fn a_book_that_holds_one_play_twice_is_refused() {
    let first = play("p-1", vec![step("read")]).expect("the play is well formed");
    let second = play("p-1", vec![step("write")]).expect("the play is well formed");
    match Playbook::new(vec![first, second]) {
        Err(error) => {
            assert_eq!(error.code(), "duplicate_play");
            assert_eq!(
                error,
                PlayError::DuplicatePlay {
                    play: "diverge:procedure:p-1".to_owned(),
                }
            );
        }
        Ok(_) => panic!("a book holding one play twice was built"),
    }
}

#[test]
fn an_empty_book_is_refused() {
    match Playbook::new(Vec::new()) {
        Err(error) => assert_eq!(error.code(), "empty_playbook"),
        Ok(_) => panic!("an empty book was built"),
    }
}

#[test]
fn every_play_refusal_code_is_a_stable_string() {
    let codes = vec![
        play_code(Vec::new()),
        play_code(vec![step("read"), step("read")]),
        play_code(vec![step("read").after(id("step", "plan"))]),
        play_code(vec![step("read").after(id("step", "read"))]),
        play_code(vec![step("read").playing(id("procedure", "p-1"))]),
    ];
    assert_eq!(
        codes,
        vec![
            "empty_play",
            "duplicate_step",
            "undeclared_step",
            "self_referencing_step",
            "self_referencing_play",
        ]
    );
    for code in codes {
        assert!(!code.is_empty());
        assert!(code.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
    }
}
