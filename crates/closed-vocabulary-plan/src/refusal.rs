//! The two refusals: a document that cannot become a registry, and a request that has no plan.

use std::fmt;

/// Why a request has no plan.
///
/// Every variant carries a stable [`code`](Self::code). A caller routes on the code and a log line carries
/// it, so no code is renamed and each new refusal gets a new one. The type is returned where a plan would
/// be (`Result<Plan, NoPlan>`), so a caller cannot mistake a refusal for a plan with no words in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoPlan {
    /// The tool name was empty or whitespace-only.
    EmptyToolName,
    /// The tool name was not spelled exactly as a declared name: it had surrounding whitespace.
    MalformedToolName {
        /// What arrived.
        found: String,
    },
    /// The registry has no tool by that name. The name is not trimmed, folded or guessed at first.
    UnknownTool {
        /// What arrived.
        tool: String,
    },
    /// An argument name in the request was empty.
    EmptyArgumentName {
        /// The tool the request named.
        tool: String,
    },
    /// The request named one argument twice.
    ///
    /// Two values for one name has no answer that does not depend on which copy was read first.
    DuplicateArgument {
        /// The tool the request named.
        tool: String,
        /// The name that appeared twice.
        argument: String,
    },
    /// The name is not exactly one of the names the tool declares.
    ///
    /// This is the exact-membership refusal: a prefix, a suffix, a different case, a different separator or
    /// a padded spelling all land here, and none of them is repaired into a match.
    OutOfVocabulary {
        /// The tool the request named.
        tool: String,
        /// The name that is outside the vocabulary.
        argument: String,
    },
    /// A required argument was not supplied.
    MissingArgument {
        /// The tool the request named.
        tool: String,
        /// The argument the tool requires.
        argument: String,
    },
    /// A value was required and the request supplied an empty or whitespace-only one.
    EmptyValue {
        /// The tool the request named.
        tool: String,
        /// The argument whose value was empty.
        argument: String,
    },
    /// A switch was given a value. A switch is present or it is not; what it means is the program's to
    /// decide, and a plan will not hand it a value to misinterpret.
    FlagCarriesValue {
        /// The tool the request named.
        tool: String,
        /// The switch.
        argument: String,
        /// The value that arrived.
        found: String,
    },
    /// The value is not the shape the argument was declared under.
    ShapeMismatch {
        /// The tool the request named.
        tool: String,
        /// The argument whose value was refused.
        argument: String,
        /// The value that arrived.
        found: String,
        /// What the shape requires, in one line.
        detail: &'static str,
    },
}

impl NoPlan {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between releases of a
    /// minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyToolName => "empty_tool_name",
            Self::MalformedToolName { .. } => "malformed_tool_name",
            Self::UnknownTool { .. } => "unknown_tool",
            Self::EmptyArgumentName { .. } => "empty_argument_name",
            Self::DuplicateArgument { .. } => "duplicate_argument",
            Self::OutOfVocabulary { .. } => "out_of_vocabulary",
            Self::MissingArgument { .. } => "missing_argument",
            Self::EmptyValue { .. } => "empty_value",
            Self::FlagCarriesValue { .. } => "flag_carries_value",
            Self::ShapeMismatch { .. } => "shape_mismatch",
        }
    }

    /// The tool this refusal is about, when it names one.
    #[must_use]
    pub fn tool(&self) -> Option<&str> {
        match self {
            Self::EmptyToolName | Self::MalformedToolName { .. } | Self::UnknownTool { .. } => None,
            Self::EmptyArgumentName { tool }
            | Self::DuplicateArgument { tool, .. }
            | Self::OutOfVocabulary { tool, .. }
            | Self::MissingArgument { tool, .. }
            | Self::EmptyValue { tool, .. }
            | Self::FlagCarriesValue { tool, .. }
            | Self::ShapeMismatch { tool, .. } => Some(tool),
        }
    }

    /// The argument this refusal is about, when it names one.
    #[must_use]
    pub fn argument(&self) -> Option<&str> {
        match self {
            Self::EmptyToolName
            | Self::MalformedToolName { .. }
            | Self::UnknownTool { .. }
            | Self::EmptyArgumentName { .. } => None,
            Self::DuplicateArgument { argument, .. }
            | Self::OutOfVocabulary { argument, .. }
            | Self::MissingArgument { argument, .. }
            | Self::EmptyValue { argument, .. }
            | Self::FlagCarriesValue { argument, .. }
            | Self::ShapeMismatch { argument, .. } => Some(argument),
        }
    }
}

impl fmt::Display for NoPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyToolName => f.write_str("the request names no tool"),
            Self::MalformedToolName { found } => write!(
                f,
                "the tool name {found:?} has surrounding whitespace, so it is not the name of any tool"
            ),
            Self::UnknownTool { tool } => {
                write!(f, "the registry declares no tool called {tool:?}")
            }
            Self::EmptyArgumentName { tool } => {
                write!(f, "a request for {tool:?} names an argument with no name")
            }
            Self::DuplicateArgument { tool, argument } => write!(
                f,
                "the request for {tool:?} names {argument:?} twice, so there is no single value for it"
            ),
            Self::OutOfVocabulary { tool, argument } => write!(
                f,
                "{tool:?} does not declare an argument called {argument:?}: its vocabulary is a closed \
                 list of exact names, and {argument:?} is not on it"
            ),
            Self::MissingArgument { tool, argument } => {
                write!(
                    f,
                    "{tool:?} requires the argument {argument:?}, which the request does not supply"
                )
            }
            Self::EmptyValue { tool, argument } => {
                write!(f, "the value supplied for {tool:?}'s {argument:?} is empty")
            }
            Self::FlagCarriesValue {
                tool,
                argument,
                found,
            } => write!(
                f,
                "{tool:?}'s {argument:?} is a switch: it is present or it is not, and it cannot carry \
                 the value {found:?}"
            ),
            Self::ShapeMismatch {
                tool,
                argument,
                found,
                detail,
            } => write!(
                f,
                "the value {found:?} supplied for {tool:?}'s {argument:?} is not the declared shape: \
                 {detail}"
            ),
        }
    }
}

impl std::error::Error for NoPlan {}

/// Why a document could not become a registry.
///
/// A registry that loads half a document is a registry whose vocabulary nobody knows, so every defect here
/// refuses the whole load: nothing is kept, and there is no partial registry to plan from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// A name was empty or whitespace-only.
    EmptyName {
        /// Which name: the tool's, an argument's, or an `argv` word's role.
        what: &'static str,
    },
    /// A name was not a printable ASCII token.
    ///
    /// A name with surrounding whitespace lands here too: it is not trimmed into a match, because trimming
    /// is how a vocabulary acquires a second spelling of one name.
    MalformedName {
        /// Which name.
        what: &'static str,
        /// What arrived.
        found: String,
    },
    /// Two tools in one document share a name.
    DuplicateTool {
        /// The name that appeared twice.
        tool: String,
    },
    /// Two arguments of one tool share a name.
    DuplicateArgument {
        /// The tool.
        tool: String,
        /// The name that appeared twice.
        argument: String,
    },
    /// A literal `argv` word, or a switch's word, is empty, padded or not printable ASCII.
    MalformedWord {
        /// The tool.
        tool: String,
        /// Which word: a template word, or a flag's word.
        what: &'static str,
        /// What arrived.
        found: String,
    },
    /// The template is empty, or every piece of it depends on an optional argument.
    ///
    /// Either way some request would expand to no words at all, and a plan that could be empty is a
    /// permission to run nothing, dressed as a permission to run something.
    EmptyTemplate {
        /// The tool.
        tool: String,
    },
    /// A template piece names an argument the tool does not declare.
    ///
    /// A template that emits a word for an argument no request can supply is a word that silently never
    /// appears, which is a template that does not describe the command it claims to.
    UnknownTemplateArgument {
        /// The tool.
        tool: String,
        /// The name the piece uses.
        argument: String,
    },
    /// An argument is declared and no template piece emits it.
    ///
    /// Accepting a name and then dropping it would make the vocabulary and the plan disagree about what the
    /// tool takes.
    UnusedArgument {
        /// The tool.
        tool: String,
        /// The argument.
        argument: String,
    },
    /// An argument declares that it must follow a name the tool does not declare.
    UnknownPrerequisite {
        /// The tool.
        tool: String,
        /// The argument carrying the declaration.
        argument: String,
        /// The prerequisite that names nothing.
        prerequisite: String,
    },
    /// The `after` edges form a cycle, so no establishment order exists.
    PrerequisiteCycle {
        /// The tool.
        tool: String,
    },
    /// A segment with no guard, or a guard around nothing.
    EmptySegment {
        /// The tool.
        tool: String,
    },
    /// An optional argument is reached outside a segment that names it.
    ///
    /// The literal that introduces an option and the value that follows it have to be one unit, or an
    /// absent argument leaves `--count` standing in `argv` with nothing after it.
    UnguardedOptional {
        /// The tool.
        tool: String,
        /// The argument.
        argument: String,
    },
    /// A required argument is only ever reached inside a segment guarded by an optional argument.
    ///
    /// The segment is emitted only when its guard is supplied, so a caller can supply this required
    /// argument and still have it silently absent from `argv`. A required argument that can vanish is
    /// worse than one that is refused: the caller sees a successful plan that does not carry the value
    /// it demanded.
    RequiredUnderOptionalGuard {
        /// The tool.
        tool: String,
        /// The required argument that can be dropped.
        argument: String,
    },
}

impl LoadError {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyName { .. } => "empty_name",
            Self::MalformedName { .. } => "malformed_name",
            Self::DuplicateTool { .. } => "duplicate_tool",
            Self::DuplicateArgument { .. } => "duplicate_argument",
            Self::MalformedWord { .. } => "malformed_word",
            Self::EmptyTemplate { .. } => "empty_template",
            Self::UnknownTemplateArgument { .. } => "unknown_template_argument",
            Self::UnusedArgument { .. } => "unused_argument",
            Self::UnknownPrerequisite { .. } => "unknown_prerequisite",
            Self::PrerequisiteCycle { .. } => "prerequisite_cycle",
            Self::EmptySegment { .. } => "empty_segment",
            Self::UnguardedOptional { .. } => "unguarded_optional",
            Self::RequiredUnderOptionalGuard { .. } => "required_under_optional_guard",
        }
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyName { what } => write!(f, "a registry document carries an empty {what}"),
            Self::MalformedName { what, found } => write!(
                f,
                "a {what} is printable ASCII with no spaces and no surrounding whitespace, and {found:?} \
                 is not"
            ),
            Self::DuplicateTool { tool } => {
                write!(f, "the document declares {tool:?} twice")
            }
            Self::DuplicateArgument { tool, argument } => {
                write!(f, "{tool:?} declares the argument {argument:?} twice")
            }
            Self::MalformedWord { tool, what, found } => write!(
                f,
                "{tool:?} carries {found:?} as {what}, and an argv word is printable ASCII with no spaces"
            ),
            Self::EmptyTemplate { tool } => write!(
                f,
                "{tool:?} has no unconditional template piece, so some request would expand to no argv \
                 words at all"
            ),
            Self::UnknownTemplateArgument { tool, argument } => write!(
                f,
                "{tool:?}'s template emits {argument:?}, which its vocabulary does not declare"
            ),
            Self::UnusedArgument { tool, argument } => write!(
                f,
                "{tool:?} declares {argument:?} and no template piece emits it"
            ),
            Self::UnknownPrerequisite {
                tool,
                argument,
                prerequisite,
            } => write!(
                f,
                "{tool:?}'s {argument:?} must follow {prerequisite:?}, which the vocabulary does not \
                 declare"
            ),
            Self::PrerequisiteCycle { tool } => write!(
                f,
                "{tool:?}'s prerequisites form a cycle, so there is no establishment order"
            ),
            Self::EmptySegment { tool } => write!(
                f,
                "{tool:?}'s template has a segment with no guard or nothing to emit"
            ),
            Self::UnguardedOptional { tool, argument } => write!(
                f,
                "{tool:?}'s {argument:?} is optional and is reached outside a segment that names it, so the \
                 literal introducing it could be emitted without it"
            ),
            Self::RequiredUnderOptionalGuard { tool, argument } => write!(
                f,
                "{tool:?}'s {argument:?} is required but is only reached under a segment guarded by an \
                 optional argument, so it could be supplied and still be absent from argv"
            ),
        }
    }
}

impl std::error::Error for LoadError {}
