//! Fixtures shared by the crate's tests.
//!
//! Every tool here is invented. The crate carries no command, platform or vendor name, and neither do the
//! tests: the vocabulary a deployment plans with is the deployment's data, so a fixture that named a real
//! program would be teaching the wrong lesson.

#![allow(dead_code)]

use closed_vocabulary_plan::{ArgumentSpec, Document, Piece, Registry, ToolSpec};

/// The registry the tests plan against: three tools, built as a Rust value.
pub fn registry() -> Registry {
    Registry::from_document(&document()).expect("the fixture document loads")
}

/// The same three tools as a [`Document`], which is the shape an operator supplies.
pub fn document() -> Document {
    Document::new()
        .tool(
            ToolSpec::new("compose-dossier")
                .argument(ArgumentSpec::token("profile"))
                .argument(ArgumentSpec::token("source").after("profile"))
                .argument(ArgumentSpec::integer("count").optional())
                .argument(ArgumentSpec::flag("dry-run", "--dry-run").optional())
                .piece(Piece::word("dossier"))
                .piece(Piece::word("compose"))
                .piece(Piece::word("--profile"))
                .piece(Piece::argument("profile"))
                .piece(Piece::word("--source"))
                .piece(Piece::argument("source"))
                .piece(Piece::segment(
                    ["count"],
                    vec![Piece::word("--count"), Piece::argument("count")],
                ))
                .piece(Piece::segment(
                    ["dry-run"],
                    vec![Piece::argument("dry-run")],
                )),
        )
        .tool(
            ToolSpec::new("render-ledger")
                // Declared out of order on purpose: the establishment order comes from the `after` edges and
                // the name tie-break, not from the order the document lists the arguments in.
                .argument(ArgumentSpec::token("zeta").after("alpha"))
                .argument(ArgumentSpec::token("alpha"))
                .argument(ArgumentSpec::token("echo").after("alpha"))
                .piece(Piece::word("ledger"))
                .piece(Piece::word("render"))
                .piece(Piece::word("--alpha"))
                .piece(Piece::argument("alpha"))
                .piece(Piece::word("--echo"))
                .piece(Piece::argument("echo"))
                .piece(Piece::word("--zeta"))
                .piece(Piece::argument("zeta")),
        )
        .tool(
            ToolSpec::new("probe-index")
                .piece(Piece::word("index"))
                .piece(Piece::word("probe")),
        )
}

/// A single-tool registry whose vocabulary is exactly `output`, `verbose` and `count`.
///
/// Used by the membership tests, where the point is which spellings are *not* on the list.
pub fn narrow() -> Registry {
    let tool = ToolSpec::new("emit-report")
        .argument(ArgumentSpec::token("output"))
        .argument(ArgumentSpec::flag("verbose", "-v").optional())
        .argument(ArgumentSpec::integer("count").optional())
        .piece(Piece::word("report"))
        .piece(Piece::word("emit"))
        .piece(Piece::word("--output"))
        .piece(Piece::argument("output"))
        .piece(Piece::segment(
            ["count"],
            vec![Piece::word("--count"), Piece::argument("count")],
        ))
        .piece(Piece::segment(
            ["verbose"],
            vec![Piece::argument("verbose")],
        ));
    Registry::from_document(&Document::new().tool(tool)).expect("the narrow document loads")
}
