//! Refusals: every way a request has no plan, and every way a document has no registry.
//!
//! Each case asserts the *code*, because the code is what a caller routes on. A refusal that names the right
//! problem but moves its code between releases is a routing table that silently stops working.

mod common;

use closed_vocabulary_plan::{
    ArgumentSpec, Document, LoadError, NoPlan, Piece, Registry, ToolSpec,
};

use common::{narrow, registry};

fn one(tool: ToolSpec) -> Document {
    Document::new().tool(tool)
}

/// A tool with one required token, used as the base for the document refusals that need a valid shell.
fn shell() -> ToolSpec {
    ToolSpec::new("emit-report")
        .argument(ArgumentSpec::token("output"))
        .piece(Piece::word("report"))
        .piece(Piece::argument("output"))
}

#[test]
fn a_request_with_no_tool_name_has_no_plan() {
    assert_eq!(
        registry().plan("", &[]).expect_err("no tool").code(),
        "empty_tool_name"
    );
    assert_eq!(
        registry().plan("   ", &[]).expect_err("no tool").code(),
        "empty_tool_name"
    );
    assert_eq!(
        registry()
            .plan(" emit-report", &[("output", "dossier.txt")])
            .expect_err("a padded name is not trimmed into a match")
            .code(),
        "malformed_tool_name"
    );
    assert_eq!(
        registry().plan("nowhere", &[]).expect_err("no tool").code(),
        "unknown_tool"
    );
}

#[test]
fn a_request_that_names_one_argument_twice_has_no_plan() {
    let refusal = narrow()
        .plan("emit-report", &[("output", "a.txt"), ("output", "b.txt")])
        .expect_err("two values for one name");
    assert_eq!(refusal.code(), "duplicate_argument");
    assert_eq!(refusal.argument(), Some("output"));
}

#[test]
fn a_request_with_an_empty_argument_name_has_no_plan() {
    let refusal = narrow()
        .plan("emit-report", &[("", "value")])
        .expect_err("no name");
    assert_eq!(refusal.code(), "empty_argument_name");
    assert_eq!(refusal.argument(), None);
    assert_eq!(refusal.tool(), Some("emit-report"));
}

#[test]
fn a_missing_required_argument_has_no_plan() {
    let refusal = narrow()
        .plan("emit-report", &[("count", "3")])
        .expect_err("the required argument is absent");
    assert_eq!(refusal.code(), "missing_argument");
    assert_eq!(refusal.argument(), Some("output"));
}

#[test]
fn an_empty_value_has_no_plan() {
    for value in ["", "   "] {
        let refusal = narrow()
            .plan("emit-report", &[("output", value)])
            .expect_err("an empty value is not a value");
        assert_eq!(refusal.code(), "empty_value", "{value:?}");
    }
}

#[test]
fn a_switch_carrying_a_value_has_no_plan() {
    let refusal = narrow()
        .plan("emit-report", &[("output", "a.txt"), ("verbose", "yes")])
        .expect_err("a switch is present or it is not");
    assert_eq!(refusal.code(), "flag_carries_value");
    assert_eq!(refusal.argument(), Some("verbose"));

    // Present and empty is the accepted spelling.
    assert!(
        narrow()
            .plan("emit-report", &[("output", "a.txt"), ("verbose", "")])
            .is_ok()
    );
}

#[test]
fn a_token_of_the_wrong_shape_has_no_plan() {
    for value in [
        "two words",
        " lead",
        "trail ",
        "-dash",
        "caf\u{e9}",
        "tab\there",
    ] {
        let refusal = narrow()
            .plan("emit-report", &[("output", value)])
            .expect_err("not a token");
        assert_eq!(refusal.code(), "shape_mismatch", "{value:?}");
    }
}

#[test]
fn an_integer_of_the_wrong_shape_has_no_plan_and_a_canonical_one_plans() {
    for value in ["007", "+1", "1e3", "12a", "0x10", "-0", "1.5", " 3"] {
        let refusal = narrow()
            .plan("emit-report", &[("output", "a.txt"), ("count", value)])
            .expect_err("not a canonical decimal integer");
        assert_eq!(refusal.code(), "shape_mismatch", "{value:?}");
    }

    for value in ["0", "7", "42", "-12"] {
        let plan = narrow()
            .plan("emit-report", &[("output", "a.txt"), ("count", value)])
            .expect("a canonical integer plans");
        assert!(
            plan.argv().contains(&value.to_owned()),
            "{value:?} is one argv word"
        );
    }
}

#[test]
fn a_document_with_an_unusable_name_is_refused() {
    let empty = ToolSpec::new("");
    assert_eq!(
        Registry::from_document(&one(empty))
            .expect_err("no name")
            .code(),
        "empty_name"
    );

    let padded = ToolSpec::new(" emit-report")
        .argument(ArgumentSpec::token("output"))
        .piece(Piece::word("report"))
        .piece(Piece::argument("output"));
    assert_eq!(
        Registry::from_document(&one(padded))
            .expect_err("a padded name is not trimmed")
            .code(),
        "malformed_name"
    );

    let bad_argument = ToolSpec::new("emit-report")
        .argument(ArgumentSpec::token("out put"))
        .piece(Piece::word("report"))
        .piece(Piece::argument("out put"));
    assert_eq!(
        Registry::from_document(&one(bad_argument))
            .expect_err("a name with a space")
            .code(),
        "malformed_name"
    );
}

#[test]
fn a_document_that_declares_one_name_twice_is_refused() {
    let twice = shell().argument(ArgumentSpec::token("output"));
    assert_eq!(
        Registry::from_document(&one(twice))
            .expect_err("two declarations of one name")
            .code(),
        "duplicate_argument"
    );

    let duplicated = Document::new().tool(shell()).tool(shell());
    assert_eq!(
        Registry::from_document(&duplicated)
            .expect_err("two tools of one name")
            .code(),
        "duplicate_tool"
    );
}

#[test]
fn a_document_with_a_malformed_word_is_refused() {
    let tool = shell().piece(Piece::word("two words"));
    assert_eq!(
        Registry::from_document(&one(tool))
            .expect_err("a word cannot carry a space")
            .code(),
        "malformed_word"
    );

    let flag = ToolSpec::new("emit-report")
        .argument(ArgumentSpec::flag("verbose", " \t"))
        .piece(Piece::word("report"))
        .piece(Piece::segment(
            ["verbose"],
            vec![Piece::argument("verbose")],
        ));
    assert_eq!(
        Registry::from_document(&one(flag))
            .expect_err("a switch's word is a word too")
            .code(),
        "malformed_word"
    );
}

#[test]
fn a_document_whose_plan_could_be_empty_is_refused() {
    let bare = ToolSpec::new("emit-report");
    assert_eq!(
        Registry::from_document(&one(bare))
            .expect_err("no template")
            .code(),
        "empty_template"
    );

    // Every piece is behind a guard, so a request that supplies none of them would expand to no words.
    let all_optional = ToolSpec::new("emit-report")
        .argument(ArgumentSpec::integer("count").optional())
        .piece(Piece::segment(
            ["count"],
            vec![Piece::word("--count"), Piece::argument("count")],
        ));
    assert_eq!(
        Registry::from_document(&one(all_optional))
            .expect_err("every piece is conditional")
            .code(),
        "empty_template"
    );
}

#[test]
fn a_document_whose_template_and_vocabulary_disagree_is_refused() {
    let unknown = shell().piece(Piece::argument("ghost"));
    assert_eq!(
        Registry::from_document(&one(unknown))
            .expect_err("the template emits an undeclared name")
            .code(),
        "unknown_template_argument"
    );

    let unused = shell().argument(ArgumentSpec::token("shadow"));
    assert_eq!(
        Registry::from_document(&one(unused))
            .expect_err("the vocabulary declares a name nothing emits")
            .code(),
        "unused_argument"
    );
}

/// A required argument reachable only inside a segment guarded by an optional argument.
///
/// The segment is emitted only when its guard is supplied, so a caller can supply the required argument
/// and still get a plan that does not carry it - a successful `argv` that silently drops a value the
/// caller demanded. The vocabulary is wrong, so it is refused at load rather than at plan time.
#[test]
fn a_required_argument_only_reachable_under_an_optional_guard_is_refused() {
    let can_vanish = ToolSpec::new("emit-report")
        .argument(ArgumentSpec::token("profile"))
        .argument(ArgumentSpec::integer("count").optional())
        .piece(Piece::word("dossier"))
        .piece(Piece::segment(
            ["count"],
            vec![
                Piece::argument("profile"),
                Piece::word("--count"),
                Piece::argument("count"),
            ],
        ));
    assert_eq!(
        Registry::from_document(&one(can_vanish))
            .expect_err("a required argument could be dropped from argv")
            .code(),
        "required_under_optional_guard"
    );

    // The same shape guarded by a *required* argument is safe and must still load: that guard is always
    // supplied, so the segment is always emitted.
    let always_emitted = ToolSpec::new("emit-report")
        .argument(ArgumentSpec::token("profile"))
        .argument(ArgumentSpec::token("mode"))
        .piece(Piece::word("dossier"))
        .piece(Piece::segment(
            ["mode"],
            vec![Piece::argument("profile"), Piece::argument("mode")],
        ));
    assert!(
        Registry::from_document(&one(always_emitted)).is_ok(),
        "a required guard always emits its segment, so nothing can vanish"
    );
}

#[test]
fn a_document_with_a_segment_that_guards_nothing_is_refused() {
    let no_guard = shell().piece(Piece::segment(
        Vec::<String>::new(),
        vec![Piece::word("--quiet")],
    ));
    assert_eq!(
        Registry::from_document(&one(no_guard))
            .expect_err("a guard that is always true")
            .code(),
        "empty_segment"
    );

    let no_emit = shell().piece(Piece::segment(["output"], Vec::new()));
    assert_eq!(
        Registry::from_document(&one(no_emit))
            .expect_err("a guard around nothing")
            .code(),
        "empty_segment"
    );
}

#[test]
fn a_document_that_reaches_an_optional_argument_outside_its_guard_is_refused() {
    // `count` is optional, and it is emitted bare: a request without it would emit neither the literal nor
    // the value, and a request with it would emit a value with no literal in front of it.
    let unguarded = ToolSpec::new("emit-report")
        .argument(ArgumentSpec::token("output"))
        .argument(ArgumentSpec::integer("count").optional())
        .piece(Piece::word("report"))
        .piece(Piece::argument("output"))
        .piece(Piece::argument("count"));
    assert_eq!(
        Registry::from_document(&one(unguarded))
            .expect_err("an option split from its literal")
            .code(),
        "unguarded_optional"
    );
}

#[test]
fn a_document_whose_prerequisites_cannot_be_ordered_is_refused() {
    let ghost = ToolSpec::new("emit-report")
        .argument(ArgumentSpec::token("output").after("ghost"))
        .piece(Piece::word("report"))
        .piece(Piece::argument("output"));
    assert_eq!(
        Registry::from_document(&one(ghost))
            .expect_err("a prerequisite that names nothing")
            .code(),
        "unknown_prerequisite"
    );

    let cycle = ToolSpec::new("emit-report")
        .argument(ArgumentSpec::token("echo").after("kilo"))
        .argument(ArgumentSpec::token("kilo").after("echo"))
        .piece(Piece::word("report"))
        .piece(Piece::argument("echo"))
        .piece(Piece::argument("kilo"));
    assert_eq!(
        Registry::from_document(&one(cycle))
            .expect_err("a cycle")
            .code(),
        "prerequisite_cycle"
    );

    let itself = ToolSpec::new("emit-report")
        .argument(ArgumentSpec::token("echo").after("echo"))
        .piece(Piece::word("report"))
        .piece(Piece::argument("echo"));
    assert_eq!(
        Registry::from_document(&one(itself))
            .expect_err("an argument cannot follow itself")
            .code(),
        "prerequisite_cycle"
    );
}

#[test]
fn every_refusal_says_what_is_wrong_in_ascii() {
    let refusals = [
        NoPlan::EmptyToolName,
        NoPlan::MalformedToolName {
            found: " emit-report".to_owned(),
        },
        NoPlan::UnknownTool {
            tool: "nowhere".to_owned(),
        },
        NoPlan::EmptyArgumentName {
            tool: "emit-report".to_owned(),
        },
        NoPlan::DuplicateArgument {
            tool: "emit-report".to_owned(),
            argument: "output".to_owned(),
        },
        NoPlan::OutOfVocabulary {
            tool: "emit-report".to_owned(),
            argument: "Output".to_owned(),
        },
        NoPlan::MissingArgument {
            tool: "emit-report".to_owned(),
            argument: "output".to_owned(),
        },
        NoPlan::EmptyValue {
            tool: "emit-report".to_owned(),
            argument: "output".to_owned(),
        },
        NoPlan::FlagCarriesValue {
            tool: "emit-report".to_owned(),
            argument: "verbose".to_owned(),
            found: "yes".to_owned(),
        },
        NoPlan::ShapeMismatch {
            tool: "emit-report".to_owned(),
            argument: "count".to_owned(),
            found: "007".to_owned(),
            detail: "an integer is canonical decimal, with no leading zeros",
        },
    ];
    for refusal in refusals {
        let rendered = refusal.to_string();
        assert!(!rendered.is_empty(), "{}", refusal.code());
        assert!(rendered.is_ascii(), "{}: {rendered}", refusal.code());
    }

    let load_errors = [
        LoadError::EmptyName { what: "tool name" },
        LoadError::MalformedName {
            what: "tool name",
            found: " emit-report".to_owned(),
        },
        LoadError::DuplicateTool {
            tool: "emit-report".to_owned(),
        },
        LoadError::DuplicateArgument {
            tool: "emit-report".to_owned(),
            argument: "output".to_owned(),
        },
        LoadError::MalformedWord {
            tool: "emit-report".to_owned(),
            what: "a template word",
            found: "two words".to_owned(),
        },
        LoadError::EmptyTemplate {
            tool: "emit-report".to_owned(),
        },
        LoadError::UnknownTemplateArgument {
            tool: "emit-report".to_owned(),
            argument: "ghost".to_owned(),
        },
        LoadError::UnusedArgument {
            tool: "emit-report".to_owned(),
            argument: "shadow".to_owned(),
        },
        LoadError::UnknownPrerequisite {
            tool: "emit-report".to_owned(),
            argument: "output".to_owned(),
            prerequisite: "ghost".to_owned(),
        },
        LoadError::PrerequisiteCycle {
            tool: "emit-report".to_owned(),
        },
        LoadError::EmptySegment {
            tool: "emit-report".to_owned(),
        },
        LoadError::UnguardedOptional {
            tool: "emit-report".to_owned(),
            argument: "count".to_owned(),
        },
    ];
    for error in load_errors {
        let rendered = error.to_string();
        assert!(!rendered.is_empty(), "{}", error.code());
        assert!(rendered.is_ascii(), "{}: {rendered}", error.code());
    }
}
