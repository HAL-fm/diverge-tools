//! The registry document shape, loaded from a JSON file the way an operator would.
//!
//! This crate does not parse JSON: an operator parses their own document with their own parser and hands the
//! resulting [`Document`] in. This test is the evidence that the shape in the crate's documentation is the
//! shape a parser produces, by mapping `tests/vectors/registry.json` into [`Document`] with nothing but a
//! JSON reader and then asserting the plans that come out.

mod common;

use closed_vocabulary_plan::{ArgumentSpec, Document, Piece, Registry, Shape, ToolSpec};
use serde_json::Value;

fn piece_from(value: &Value) -> Piece {
    if let Some(word) = value.get("word").and_then(Value::as_str) {
        return Piece::word(word);
    }
    if let Some(name) = value.get("argument").and_then(Value::as_str) {
        return Piece::argument(name);
    }
    if let Some(segment) = value.get("segment") {
        let when: Vec<&str> = segment["when"]
            .as_array()
            .expect("a guard is an array")
            .iter()
            .map(|name| name.as_str().expect("a name is a string"))
            .collect();
        let emit = segment["emit"]
            .as_array()
            .expect("a segment emits pieces")
            .iter()
            .map(piece_from)
            .collect();
        return Piece::segment(when, emit);
    }
    panic!("a piece is a word, an argument or a segment: {value}");
}

fn document() -> Document {
    let value: Value =
        serde_json::from_str(include_str!("vectors/registry.json")).expect("the fixture parses");
    let tools = value["tools"]
        .as_array()
        .expect("the document holds an array of tools");

    let mut document = Document::new();
    for tool in tools {
        let mut spec = ToolSpec::new(tool["name"].as_str().expect("a tool has a name"));
        for declared in tool["arguments"]
            .as_array()
            .expect("a tool holds an array of arguments")
        {
            let shape = match declared["shape"].as_str().expect("an argument has a shape") {
                "token" => Shape::Token,
                "integer" => Shape::Integer,
                "flag" => Shape::flag(declared["word"].as_str().expect("a flag has a word")),
                other => panic!("{other} is not a shape this document uses"),
            };
            let after: Vec<String> = declared["after"]
                .as_array()
                .map(|after| {
                    after
                        .iter()
                        .map(|name| name.as_str().expect("a name is a string").to_owned())
                        .collect()
                })
                .unwrap_or_default();
            spec = spec.argument(ArgumentSpec {
                name: declared["name"]
                    .as_str()
                    .expect("an argument has a name")
                    .to_owned(),
                shape,
                // Absent means required: the permissive direction is never the default.
                required: declared["required"].as_bool().unwrap_or(true),
                after,
            });
        }
        for piece in tool["template"]
            .as_array()
            .expect("a tool holds an array of pieces")
        {
            spec = spec.piece(piece_from(piece));
        }
        document = document.tool(spec);
    }
    document
}

fn registry() -> Registry {
    Registry::from_document(&document()).expect("the document in the fixture loads")
}

#[test]
fn the_documented_document_shape_loads() {
    let registry = registry();
    assert_eq!(registry.len(), 3);
    let names: Vec<&str> = registry.tools().collect();
    assert_eq!(names, ["compose-dossier", "probe-index", "render-ledger"]);
    assert!(registry.tool("nowhere").is_none());
}

#[test]
fn the_document_plans_a_full_request() {
    let plan = registry()
        .plan(
            "compose-dossier",
            &[
                ("profile", "quartz"),
                ("source", "lantern"),
                ("count", "3"),
                ("dry-run", ""),
            ],
        )
        .expect("the fixture plans");
    assert_eq!(
        plan.argv(),
        [
            "dossier",
            "compose",
            "--profile",
            "quartz",
            "--source",
            "lantern",
            "--count",
            "3",
            "--dry-run"
        ]
    );
    assert_eq!(
        plan.prerequisites(),
        ["count", "dry-run", "profile", "source"],
        "every supplied argument is established, in the declared order with the name as tie-break"
    );
}

#[test]
fn the_document_plans_a_request_with_its_optionals_absent() {
    let plan = registry()
        .plan(
            "compose-dossier",
            &[("source", "lantern"), ("profile", "quartz")],
        )
        .expect("the fixture plans");
    assert_eq!(
        plan.argv(),
        [
            "dossier",
            "compose",
            "--profile",
            "quartz",
            "--source",
            "lantern"
        ],
        "the request was listed in the opposite order to the template, and the argv is the template's"
    );
}

#[test]
fn the_documented_arguments_must_be_spelled_exactly() {
    for (candidate, code) in [
        ("Profile", "out_of_vocabulary"),
        ("profiles", "out_of_vocabulary"),
        ("pro", "out_of_vocabulary"),
        ("dry_run", "out_of_vocabulary"),
    ] {
        let refusal = registry()
            .plan(
                "compose-dossier",
                &[(candidate, "quartz"), ("source", "lantern")],
            )
            .expect_err("a near miss has no plan");
        assert_eq!(refusal.code(), code, "{candidate:?}");
    }

    let refusal = registry()
        .plan(
            "compose-dossier",
            &[("dry-run", "yes"), ("profile", "q"), ("source", "s")],
        )
        .expect_err("a switch carries no value");
    assert_eq!(refusal.code(), "flag_carries_value");
}

#[test]
fn the_fixture_declares_its_arguments_out_of_order_on_purpose() {
    // `render-ledger` lists `zeta` first and `alpha` second, and `zeta` follows `alpha`. The establishment
    // order is the edges and the name tie-break, so it is alpha, echo, zeta.
    let registry = registry();
    let tool = registry.tool("render-ledger").expect("the tool");
    assert_eq!(tool.establishment_order(), ["alpha", "echo", "zeta"]);
    assert_eq!(
        tool.arguments().map(|(name, _)| name).collect::<Vec<_>>(),
        ["alpha", "echo", "zeta"],
        "the vocabulary is listed in name order whatever the document's order was"
    );

    let plan = registry
        .plan(
            "render-ledger",
            &[("zeta", "zed"), ("alpha", "able"), ("echo", "east")],
        )
        .expect("it plans");
    assert_eq!(plan.prerequisites(), ["alpha", "echo", "zeta"]);
}

#[test]
fn the_document_holds_a_tool_with_no_vocabulary() {
    let registry = registry();
    let tool = registry.tool("probe-index").expect("the tool");
    assert_eq!(tool.arguments().count(), 0);
    assert!(!tool.declares("anything"));
    assert_eq!(
        registry.plan("probe-index", &[]).expect("it plans").argv(),
        ["index", "probe"]
    );
}

#[test]
fn the_fixture_is_the_documentation_shape() {
    // The crate's documentation shows this document with the `compose-dossier` tool. If the fixture and the
    // documented shape drift apart, one of them is wrong and this test says so: the same registry can be
    // built as a Rust value, and both loads produce the same plan.
    let built = common::registry();
    let loaded = registry();
    assert_eq!(built.len(), loaded.len());

    let request = [("profile", "quartz"), ("source", "lantern"), ("count", "3")];
    assert_eq!(
        built.plan("compose-dossier", &request).expect("it plans"),
        loaded.plan("compose-dossier", &request).expect("it plans")
    );
    assert_eq!(
        built.tool("render-ledger").expect("the tool"),
        loaded.tool("render-ledger").expect("the tool")
    );
}
