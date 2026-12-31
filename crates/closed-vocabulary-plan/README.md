# closed-vocabulary-plan

A tool's argument names as a closed vocabulary, supplied as data, and a deterministic `argv` plan
built from it, or no plan at all. An agent choosing an `argv` on a caller's behalf needs a boundary
that is a list of exact names rather than a pattern: there is no prefix match, no case folding and no
trimming here, and a name that is not on the list has no plan.

## Inputs and outputs

The caller builds a document, loads it once, and asks for plans:

- `ToolSpec::new("emit-report")` starts a tool. `.argument(ArgumentSpec::token("output"))` adds one
  name to the vocabulary; `ArgumentSpec::integer`, `ArgumentSpec::flag(name, "--dry-run")`,
  `.optional()` and `.after("profile")` declare shape, optionality and establishment order.
- `.piece(Piece::word("report"))`, `Piece::argument("output")` and
  `Piece::segment(["count"], vec![...])` are the template `argv` is expanded from, in the order the
  template writes it. A segment emits only when every argument it names was supplied.
- `Document::new().tool(tool)` collects tools; the document order is not information.
- `Registry::from_document(&Document) -> Result<Registry, LoadError>` validates the whole document at
  once. A registry that would half-load does not load.
- `Registry::plan(tool, &[(&str, &str)]) -> Result<Plan, NoPlan>` answers a plan.
  `Plan::argv() -> &[String]` is the command line and `Plan::prerequisites() -> &[String]` is the
  declared establishment order of the arguments the plan actually uses, both independent of the order
  the caller listed its arguments in.

A `Plan` has private fields and is only ever built by this crate, so there is no path that returns a
plan holding no words.

## Refusal codes

Two error types, both with stable codes.

`NoPlan` is why a request has no plan:

| code | what it means |
|---|---|
| `empty_tool_name` | the tool name in the request was empty or whitespace only |
| `malformed_tool_name` | the tool name had surrounding whitespace |
| `unknown_tool` | the registry declares no tool by that name; the name is not trimmed or guessed at first |
| `empty_argument_name` | the request names an argument with no name |
| `duplicate_argument` | the request names one argument twice, so there is no single value for it |
| `out_of_vocabulary` | the name is not exactly one of the names the tool declares |
| `missing_argument` | a required argument was not supplied |
| `empty_value` | a value was required and the request supplied an empty one |
| `flag_carries_value` | a switch was given a value |
| `shape_mismatch` | the value is not the shape the argument was declared under |

`LoadError` is why a document could not become a registry: `empty_name`, `malformed_name`,
`duplicate_tool`, `duplicate_argument`, `malformed_word`, `empty_template`,
`unknown_template_argument`, `unused_argument`, `unknown_prerequisite`, `prerequisite_cycle`,
`empty_segment`, `unguarded_optional`, `required_under_optional_guard`.

None of those is a permission, and none of them is an empty command line.

## Seams the caller supplies

The crate owns no seam. The vocabulary document arrives as the `Document` value the operator built
from their own storage, so an operator who parses JSON keeps their parser; no file is opened, no
environment variable is read and no clock is consulted. That is safe because everything risky happens
before the crate is called and everything after it is a value: a document is validated in full or
refused in full, and a request either has a plan with words in it or a coded `NoPlan` saying why.

## Example

This is the crate's own doctest, with the hidden `main` wrapper written out.

```rust
use closed_vocabulary_plan::{ArgumentSpec, Document, Piece, Registry, ToolSpec};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let tool = ToolSpec::new("emit-report")
        .argument(ArgumentSpec::token("output"))
        .piece(Piece::word("report"))
        .piece(Piece::word("--output"))
        .piece(Piece::argument("output"));
    let registry = Registry::from_document(&Document::new().tool(tool))?;

    let plan = registry.plan("emit-report", &[("output", "dossier.txt")])?;
    assert_eq!(plan.argv(), ["report", "--output", "dossier.txt"]);
    assert_eq!(plan.prerequisites(), ["output"]);

    // A name that is not on the list has no plan, and the refusal says which name it was.
    let refusal = registry
        .plan("emit-report", &[("out", "dossier.txt")])
        .expect_err("a near miss has no plan");
    assert_eq!(refusal.code(), "out_of_vocabulary");
    assert_eq!(refusal.argument(), Some("out"));
    Ok(())
}
```
