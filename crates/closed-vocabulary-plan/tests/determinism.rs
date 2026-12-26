//! Determinism: the same tool and arguments, in any order, produce one argv and one prerequisite list.
//!
//! Two requests that differ only in the order their arguments were listed must be indistinguishable. That is
//! what makes a plan something a reviewer can compare: a plan that moves when a caller reorders a literal is
//! a plan two readers can disagree about without either being wrong.

mod common;

use closed_vocabulary_plan::{ArgumentSpec, Document, Piece, Registry, ToolSpec};

use common::registry;

/// The same three arguments, listed three ways.
const FORWARD: [(&str, &str); 3] = [("profile", "quartz"), ("source", "lantern"), ("count", "3")];
const BACKWARD: [(&str, &str); 3] = [("count", "3"), ("source", "lantern"), ("profile", "quartz")];
const SCRAMBLED: [(&str, &str); 3] = [("source", "lantern"), ("count", "3"), ("profile", "quartz")];

#[test]
fn the_argv_is_identical_whichever_order_the_arguments_arrive_in() {
    let registry = registry();
    let forward = registry
        .plan("compose-dossier", &FORWARD)
        .expect("the forward request plans");
    let backward = registry
        .plan("compose-dossier", &BACKWARD)
        .expect("the backward request plans");
    let scrambled = registry
        .plan("compose-dossier", &SCRAMBLED)
        .expect("the scrambled request plans");

    assert_eq!(
        forward.argv(),
        [
            "dossier",
            "compose",
            "--profile",
            "quartz",
            "--source",
            "lantern",
            "--count",
            "3"
        ],
        "the argv follows the template, not the request"
    );
    assert_eq!(forward, backward);
    assert_eq!(forward, scrambled);
    assert_eq!(forward.render(), backward.render());
    assert_eq!(forward.render(), scrambled.render());
}

#[test]
fn prerequisites_follow_the_declared_edges_not_the_request_order() {
    let registry = registry();
    // `source` declares `after: ["profile"]`. The request lists `source` first, and the plan still says
    // `profile` is established first, because the order is a property of the document.
    let plan = registry
        .plan(
            "compose-dossier",
            &[("source", "lantern"), ("profile", "quartz")],
        )
        .expect("the request plans");
    assert_eq!(plan.prerequisites(), ["profile", "source"]);

    let reversed = registry
        .plan(
            "compose-dossier",
            &[("profile", "quartz"), ("source", "lantern")],
        )
        .expect("the request plans");
    assert_eq!(plan.prerequisites(), reversed.prerequisites());
}

#[test]
fn the_tie_break_between_two_independent_prerequisites_is_the_name() {
    let registry = registry();
    // `zeta` and `echo` both declare `after: ["alpha"]`, and the document lists `zeta` first. The order the
    // plan reports is the name order of the arguments that are ready at the same time.
    let plan = registry
        .plan(
            "render-ledger",
            &[("zeta", "zed"), ("echo", "east"), ("alpha", "able")],
        )
        .expect("the request plans");
    assert_eq!(plan.prerequisites(), ["alpha", "echo", "zeta"]);
    assert_eq!(
        plan.argv(),
        [
            "ledger", "render", "--alpha", "able", "--echo", "east", "--zeta", "zed"
        ]
    );

    // Reversing the request changes neither list.
    let reversed = registry
        .plan(
            "render-ledger",
            &[("alpha", "able"), ("echo", "east"), ("zeta", "zed")],
        )
        .expect("the request plans");
    assert_eq!(plan, reversed);
}

#[test]
fn declaring_the_arguments_in_another_order_changes_nothing() {
    // The same tool twice: once with its arguments declared in name order, once reversed. Both documents
    // declare the same edges, so both plans are equal.
    let ascending = Registry::from_document(
        &Document::new().tool(
            ToolSpec::new("emit-report")
                .argument(ArgumentSpec::token("echo"))
                .argument(ArgumentSpec::token("hotel").after("echo"))
                .argument(ArgumentSpec::token("kilo").after("echo"))
                .piece(Piece::word("report"))
                .piece(Piece::word("--echo"))
                .piece(Piece::argument("echo"))
                .piece(Piece::word("--hotel"))
                .piece(Piece::argument("hotel"))
                .piece(Piece::word("--kilo"))
                .piece(Piece::argument("kilo")),
        ),
    )
    .expect("the document loads");

    let descending = Registry::from_document(
        &Document::new().tool(
            ToolSpec::new("emit-report")
                .argument(ArgumentSpec::token("kilo").after("echo").after("echo"))
                .argument(ArgumentSpec::token("hotel").after("echo"))
                .argument(ArgumentSpec::token("echo"))
                .piece(Piece::word("report"))
                .piece(Piece::word("--echo"))
                .piece(Piece::argument("echo"))
                .piece(Piece::word("--hotel"))
                .piece(Piece::argument("hotel"))
                .piece(Piece::word("--kilo"))
                .piece(Piece::argument("kilo")),
        ),
    )
    .expect("a repeated edge is one edge");

    let request = [("kilo", "k"), ("hotel", "h"), ("echo", "e")];
    let first = ascending.plan("emit-report", &request).expect("it plans");
    let second = descending.plan("emit-report", &request).expect("it plans");

    // Repeating one argument in the document is not allowed; the second document above repeats the *edge*,
    // which the loader folds. The two documents therefore describe one tool.
    assert_eq!(first, second);
    assert_eq!(first.prerequisites(), ["echo", "hotel", "kilo"]);
    assert_eq!(
        first.argv(),
        ["report", "--echo", "e", "--hotel", "h", "--kilo", "k"]
    );
}

#[test]
fn an_optional_segment_appears_only_when_its_argument_was_supplied() {
    let registry = registry();
    let without = registry
        .plan(
            "compose-dossier",
            &[("profile", "quartz"), ("source", "lantern")],
        )
        .expect("it plans");
    assert_eq!(
        without.argv(),
        [
            "dossier",
            "compose",
            "--profile",
            "quartz",
            "--source",
            "lantern"
        ],
        "an absent optional argument contributes no word, and leaves no dangling literal"
    );

    let with_count = registry
        .plan(
            "compose-dossier",
            &[("count", "3"), ("source", "lantern"), ("profile", "quartz")],
        )
        .expect("it plans");
    assert_eq!(
        with_count.argv(),
        [
            "dossier",
            "compose",
            "--profile",
            "quartz",
            "--source",
            "lantern",
            "--count",
            "3"
        ]
    );

    let with_flag = registry
        .plan(
            "compose-dossier",
            &[
                ("dry-run", ""),
                ("profile", "quartz"),
                ("source", "lantern"),
            ],
        )
        .expect("it plans");
    assert_eq!(
        with_flag.argv(),
        [
            "dossier",
            "compose",
            "--profile",
            "quartz",
            "--source",
            "lantern",
            "--dry-run"
        ]
    );
}

#[test]
fn the_plan_renders_as_one_ascii_line() {
    let plan = registry()
        .plan("compose-dossier", &FORWARD)
        .expect("it plans");
    let rendered = plan.render();
    assert!(rendered.is_ascii(), "{rendered:?}");
    assert_eq!(
        rendered,
        "plan closed-vocabulary-plan.plan/v1 tool=compose-dossier prerequisites=[count profile source] \
         argv=[dossier compose --profile quartz --source lantern --count 3]"
    );
    assert_eq!(plan.to_string(), rendered);
}
