//! Exact membership: a name is on the list or it is not, and every near miss is refused.
//!
//! The crate's whole claim is that the vocabulary is a closed list rather than a pattern. A test that only
//! proves a declared name works, and an undeclared one does not, leaves the interesting half untested: the
//! spellings that a pattern matcher would have accepted. So the list below is walked one candidate at a
//! time, and each is asserted to be refused with the same code.

mod common;

use closed_vocabulary_plan::{ArgumentSpec, Document, NoPlan, Piece, Registry, ToolSpec};

use common::{narrow, registry};

#[test]
fn exactly_the_declared_name_is_in_the_vocabulary() {
    let plan = narrow()
        .plan("emit-report", &[("output", "dossier.txt")])
        .expect("a declared name plans");
    assert_eq!(
        plan.argv(),
        ["report", "emit", "--output", "dossier.txt"],
        "the token is emitted as one word"
    );
}

/// The near misses a pattern would have folded onto `output`: a prefix, a suffix, a longer word, a different
/// case in three shapes, two other separators, and three padded spellings.
const NEAR_MISSES: [&str; 12] = [
    "out", "outpu", "outputs", "outputt", "Output", "OUTPUT", "outPut", "out-put", "out_put",
    " output", "output ", "output\t",
];

#[test]
fn every_near_miss_of_a_declared_name_is_out_of_vocabulary() {
    let registry = narrow();
    for candidate in NEAR_MISSES {
        let refusal = registry
            .plan(
                "emit-report",
                &[(candidate, "value"), ("output", "dossier.txt")],
            )
            .expect_err("a near miss has no plan");
        assert_eq!(
            refusal.code(),
            "out_of_vocabulary",
            "{candidate:?} was accepted or refused for another reason"
        );
        assert_eq!(
            refusal.argument(),
            Some(candidate),
            "{candidate:?} is the name the refusal must name"
        );
        assert_eq!(
            refusal.tool(),
            Some("emit-report"),
            "{candidate:?}: the refusal must name the tool"
        );
    }
}

#[test]
fn a_declared_name_does_not_cover_a_longer_name_that_starts_with_it() {
    // `out` and `output` are two different names. Declaring `output` must not make `out` a synonym, and
    // declaring `out` must not make `output` one either.
    for candidate in ["out", "outputx"] {
        assert_eq!(
            narrow()
                .plan("emit-report", &[(candidate, "value")])
                .map_err(|refusal| refusal.code()),
            Err("out_of_vocabulary"),
            "{candidate:?} must not be read as a declared name"
        );
    }
}

#[test]
fn case_is_not_folded_in_either_direction() {
    let tool = ToolSpec::new("case-tool")
        .argument(ArgumentSpec::token("Output"))
        .piece(Piece::word("tool"))
        .piece(Piece::argument("Output"));
    let registry =
        Registry::from_document(&Document::new().tool(tool)).expect("the document loads");

    assert!(
        registry
            .plan("case-tool", &[("Output", "dossier.txt")])
            .is_ok(),
        "the declared spelling plans"
    );
    let refusal = registry
        .plan("case-tool", &[("output", "dossier.txt")])
        .expect_err("a folded spelling has no plan");
    assert_eq!(refusal.code(), "out_of_vocabulary");
    assert_eq!(refusal.argument(), Some("output"));
}

#[test]
fn the_tool_name_is_matched_exactly_too() {
    let registry = registry();
    for candidate in [
        "Compose-Dossier",
        "COMPOSE-DOSSIER",
        "compose_dossier",
        "compose",
        " compose-dossier",
        "compose-dossier ",
    ] {
        let refusal = registry
            .plan(candidate, &[("profile", "quartz"), ("source", "lantern")])
            .expect_err("a near miss of the tool name has no plan");
        assert_eq!(
            refusal.code(),
            if candidate.trim() == candidate {
                "unknown_tool"
            } else {
                "malformed_tool_name"
            },
            "{candidate:?} must not resolve to a declared tool"
        );
    }
}

#[test]
fn a_tool_that_declares_no_arguments_accepts_none() {
    let registry = registry();
    let plan = registry
        .plan("probe-index", &[])
        .expect("a tool with no arguments still plans");
    assert_eq!(plan.argv(), ["index", "probe"]);
    assert!(plan.prerequisites().is_empty());

    // The vocabulary is empty, and an empty list is still a closed one.
    let refusal = registry
        .plan("probe-index", &[("anything", "value")])
        .expect_err("any name is outside an empty vocabulary");
    assert_eq!(refusal.code(), "out_of_vocabulary");
    assert_eq!(refusal.argument(), Some("anything"));
}

#[test]
fn an_empty_registry_plans_nothing() {
    let registry = Registry::new();
    assert!(registry.is_empty());
    let refusal = registry
        .plan("compose-dossier", &[])
        .expect_err("an empty registry has no tool");
    assert_eq!(refusal.code(), "unknown_tool");
    assert_eq!(
        refusal,
        NoPlan::UnknownTool {
            tool: "compose-dossier".to_owned()
        }
    );
}
