//! A tool's argument names as a closed vocabulary, and a deterministic `argv` plan built from it, or no
//! plan at all.
//!
//! An agent that runs a program on a caller's behalf is choosing an `argv`. Once the caller can spell an
//! argument, the program's own vocabulary is the boundary, and a boundary that is matched by pattern is not
//! a boundary. So a tool declares, as data, the exact names it accepts, the shape each name's value must
//! take, and a plan template; this crate validates a request against that declaration and expands the
//! template into the words that would be executed.
//!
//! # Exact membership, not pattern matching
//!
//! An argument is accepted when, and only when, its name is byte for byte one of the names declared for
//! that tool. There is no prefix match, no substring match, no case folding, no trimming and no separator
//! normalisation. For a tool that declares `output`, every one of `out`, `outputs`, `Output`, `OUTPUT`,
//! `out-put`, `out_put` and `" output"` is outside the vocabulary and is refused with the code
//! `out_of_vocabulary`; the tests in `tests/membership.rs` walk that list one near miss at a time.
//!
//! The same rule applies to the tool name: `compose-dossier` is not `Compose-Dossier`, and a name with
//! surrounding whitespace is refused rather than trimmed into a match.
//!
//! # No plan is a value, not an empty `argv`
//!
//! [`Registry::plan`] answers `Result<Plan, NoPlan>`. There is no path that returns a [`Plan`] holding no
//! words: a [`Plan`] has private fields, is only ever built by this crate, and the registry refuses a
//! document whose template could expand to nothing ([`LoadError`] code `empty_template`). A caller who
//! wants to run something has to match on a [`Plan`], and a caller who does not have one has a coded
//! [`NoPlan`] saying why - an unknown tool, a name outside the vocabulary, a value of the wrong shape, a
//! required argument that was not supplied. None of those is a permission and none of them is an empty
//! command line.
//!
//! # The plan is deterministic
//!
//! Two things have to hold, and both are tested:
//!
//! * The `argv` comes from the template, in the order the template writes it. Nothing in the expansion
//!   walks a map, so the result cannot depend on hash order or on the order the caller listed its
//!   arguments in.
//! * The prerequisite list is the declared establishment order of the arguments the plan actually uses,
//!   computed once when the document is loaded by a topological sort over the declared `after` edges
//!   whose tie-break is the argument's own name, then filtered to the supplied set. Supplying the same
//!   arguments in a different order, or declaring them in a different order in the document, produces the
//!   same prerequisites: `tests/determinism.rs` builds each plan from three different argument orders and
//!   asserts one `argv` and one prerequisite list.
//!
//! # Vocabulary and templates are pure data
//!
//! No file is opened, no environment variable is read and no clock is consulted. The document arrives as
//! the [`Document`] value the operator built from their own storage, and [`Registry::from_document`]
//! validates it. An operator who parses JSON keeps their parser; the shape this crate reads is:
//!
//! ```json
//! {
//!   "tools": [
//!     {
//!       "name": "compose-dossier",
//!       "arguments": [
//!         {"name": "profile", "shape": "token", "required": true},
//!         {"name": "source", "shape": "token", "required": true, "after": ["profile"]},
//!         {"name": "count", "shape": "integer"},
//!         {"name": "dry-run", "shape": "flag", "word": "--dry-run"}
//!       ],
//!       "template": [
//!         {"word": "dossier"},
//!         {"word": "compose"},
//!         {"word": "--profile"},
//!         {"argument": "profile"},
//!         {"segment": {"when": ["count"], "emit": [{"word": "--count"}, {"argument": "count"}]}}
//!       ]
//!     }
//!   ]
//! }
//! ```
//!
//! `tests/document.rs` loads exactly that document from `tests/vectors/registry.json`, maps it into
//! [`Document`], and asserts the plan it produces.
//!
//! # What a tool declares
//!
//! * `name` - the tool's name, matched exactly.
//! * `arguments` - the closed vocabulary. Each entry is a name, a [`Shape`], whether it is required
//!   (default: required, so an operator has to say `optional` on purpose), and the arguments that must be
//!   established before it (`after`).
//! * `template` - the [`Piece`]s that become `argv`. A [`Piece::Word`] is copied; a [`Piece::Argument`]
//!   contributes the word its argument's shape emits; a [`Piece::Segment`] contributes its pieces only
//!   when every argument it names was supplied.
//!
//! A document is validated hard, because a registry that half-loads is a registry whose vocabulary nobody
//! knows: an empty template, a template naming an undeclared argument, a declared argument that no piece
//! emits, a prerequisite that names nothing declared, a dependency cycle, a segment with no guard, and an
//! optional argument reached outside a segment that guards it are each a [`LoadError`] with its own code.
//!
//! # Example
//!
//! ```
//! use closed_vocabulary_plan::{ArgumentSpec, Document, Piece, Registry, ToolSpec};
//!
//! let tool = ToolSpec::new("emit-report")
//!     .argument(ArgumentSpec::token("output"))
//!     .piece(Piece::word("report"))
//!     .piece(Piece::word("--output"))
//!     .piece(Piece::argument("output"));
//! let registry = Registry::from_document(&Document::new().tool(tool))?;
//!
//! let plan = registry.plan("emit-report", &[("output", "dossier.txt")])?;
//! assert_eq!(plan.argv(), ["report", "--output", "dossier.txt"]);
//! assert_eq!(plan.prerequisites(), ["output"]);
//!
//! // A name that is not on the list has no plan, and the refusal says which name it was.
//! let refusal = registry
//!     .plan("emit-report", &[("out", "dossier.txt")])
//!     .expect_err("a near miss has no plan");
//! assert_eq!(refusal.code(), "out_of_vocabulary");
//! assert_eq!(refusal.argument(), Some("out"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![deny(missing_docs)]

use std::fmt;

mod plan;
mod refusal;
mod registry;
mod shape;

pub use plan::Plan;
pub use refusal::{LoadError, NoPlan};
pub use registry::{Registry, Tool};
pub use shape::Shape;

/// The tag a rendered plan carries, so a reader of a diff knows which shape it was rendered in.
pub const PLAN_SCHEMA: &str = "closed-vocabulary-plan.plan/v1";

/// One piece of a tool's plan template.
///
/// A piece expands to zero or more `argv` words. Which of the two it is depends only on the pieces and the
/// set of arguments that were supplied, never on the order they arrived in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// A literal `argv` word, copied into the plan as it is written.
    Word(String),
    /// A declared argument: the word its shape emits, when the argument was supplied.
    ///
    /// A required argument is always supplied by the time a plan is built, so this piece is always emitted
    /// for one. An optional argument must appear inside a [`Piece::Segment`] that names it, so that the
    /// literal that introduces it and the value cannot be separated.
    Argument(String),
    /// Pieces emitted together, only when every argument in `when` was supplied.
    ///
    /// This is how an option exists at all: `--count 3` is a segment whose `when` names `count`, and a
    /// request without `count` emits neither word. A segment whose `when` is empty or whose `emit` is empty
    /// is refused at load, because a guard that is always true and a guard around nothing are both
    /// mistakes worth catching before a request does.
    Segment {
        /// The arguments that must all be supplied for this segment to be emitted.
        when: Vec<String>,
        /// The pieces emitted when the guard holds.
        emit: Vec<Piece>,
    },
}

impl Piece {
    /// A literal `argv` word.
    #[must_use]
    pub fn word(word: impl Into<String>) -> Self {
        Self::Word(word.into())
    }

    /// A reference to a declared argument.
    #[must_use]
    pub fn argument(name: impl Into<String>) -> Self {
        Self::Argument(name.into())
    }

    /// A group emitted only when every argument it names was supplied.
    #[must_use]
    pub fn segment(when: impl IntoIterator<Item = impl Into<String>>, emit: Vec<Self>) -> Self {
        Self::Segment {
            when: when.into_iter().map(Into::into).collect(),
            emit,
        }
    }
}

/// One name in a tool's vocabulary, what its value must look like, and what it depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgumentSpec {
    /// The declared name. It is the whole of the vocabulary: a request is matched against this string and
    /// nothing else.
    pub name: String,
    /// What a supplied value must look like, and what word the argument contributes to `argv`.
    pub shape: Shape,
    /// Whether a request without this argument is refused.
    ///
    /// Constructors set this to `true`: an argument is required unless the operator says
    /// [`ArgumentSpec::optional`] on purpose, so the permissive direction is never the default.
    pub required: bool,
    /// The arguments that must be established before this one.
    ///
    /// The edges are data; the order they are listed in is not. Load computes the establishment order with
    /// a topological sort whose tie-break is the argument's name, so two documents that declare the same
    /// edges in a different order produce the same prerequisites.
    pub after: Vec<String>,
}

impl ArgumentSpec {
    /// An argument whose value is one [`Shape::Token`] word, required.
    #[must_use]
    pub fn token(name: impl Into<String>) -> Self {
        Self::new(name, Shape::Token)
    }

    /// An argument whose value is one canonical decimal [`Shape::Integer`] word, required.
    #[must_use]
    pub fn integer(name: impl Into<String>) -> Self {
        Self::new(name, Shape::Integer)
    }

    /// A bare switch: the argument is present or it is not, and its value must be empty.
    #[must_use]
    pub fn flag(name: impl Into<String>, word: impl Into<String>) -> Self {
        Self::new(name, Shape::flag(word))
    }

    fn new(name: impl Into<String>, shape: Shape) -> Self {
        Self {
            name: name.into(),
            shape,
            required: true,
            after: Vec::new(),
        }
    }

    /// Make this argument optional. It is then emitted only inside a segment that names it, and its absence
    /// is not a refusal.
    #[must_use]
    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    /// Declare that this argument must be established after `prerequisite`.
    #[must_use]
    pub fn after(mut self, prerequisite: impl Into<String>) -> Self {
        self.after.push(prerequisite.into());
        self
    }
}

/// One tool: its name, its closed vocabulary, and the template a plan is expanded from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSpec {
    /// The tool's name, matched exactly.
    pub name: String,
    /// The declared vocabulary. A name not listed here is not an argument of this tool.
    pub arguments: Vec<ArgumentSpec>,
    /// The pieces `argv` is expanded from, in the order they are written.
    pub template: Vec<Piece>,
}

impl ToolSpec {
    /// A tool with a name and nothing else. Loading it without a vocabulary and a template is refused.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            arguments: Vec::new(),
            template: Vec::new(),
        }
    }

    /// Add an argument to the vocabulary.
    #[must_use]
    pub fn argument(mut self, argument: ArgumentSpec) -> Self {
        self.arguments.push(argument);
        self
    }

    /// Add a template piece, in the order the plan should emit it.
    #[must_use]
    pub fn piece(mut self, piece: Piece) -> Self {
        self.template.push(piece);
        self
    }
}

/// The registry document: tools, in the order the operator lists them.
///
/// The order is not information. A tool is found by its exact name, and the establishment order of its
/// arguments is computed from the declared edges rather than from the order anything is listed in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    /// The tools the registry holds.
    pub tools: Vec<ToolSpec>,
}

impl Document {
    /// An empty document. Loading it produces an empty registry, which refuses every tool.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a tool to the document.
    #[must_use]
    pub fn tool(mut self, tool: ToolSpec) -> Self {
        self.tools.push(tool);
        self
    }
}

/// Whether a string is a printable ASCII token: no spaces, no control characters.
pub(crate) fn is_token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
}

/// Refuse a name that is empty, padded or not a printable ASCII token.
pub(crate) fn check_name<'a>(what: &'static str, name: &'a str) -> Result<&'a str, LoadError> {
    if name.trim().is_empty() {
        return Err(LoadError::EmptyName { what });
    }
    if !is_token(name) {
        return Err(LoadError::MalformedName {
            what,
            found: name.to_owned(),
        });
    }
    Ok(name)
}

/// Refuse an `argv` word that is empty, padded or not a printable ASCII token.
pub(crate) fn check_word(tool: &str, what: &'static str, word: &str) -> Result<(), LoadError> {
    if !is_token(word) {
        return Err(LoadError::MalformedWord {
            tool: tool.to_owned(),
            what,
            found: word.to_owned(),
        });
    }
    Ok(())
}

impl fmt::Display for Piece {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Word(word) => write!(f, "word {word:?}"),
            Self::Argument(name) => write!(f, "argument {name:?}"),
            Self::Segment { when, emit } => {
                write!(
                    f,
                    "segment when [{}] with {} pieces",
                    when.join(" "),
                    emit.len()
                )
            }
        }
    }
}
