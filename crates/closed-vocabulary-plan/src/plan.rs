//! The plan itself: the words, and the order the arguments must be established in.

use std::fmt;

use crate::PLAN_SCHEMA;

/// What a request resolves to: the `argv` the tool would run with, and the prerequisites that lead to it.
///
/// A `Plan` cannot be built outside this crate and cannot be empty, so holding one is the only way a caller
/// gets to run something, and holding one means the registry accepted every name it carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    tool: String,
    argv: Vec<String>,
    prerequisites: Vec<String>,
}

impl Plan {
    /// Build a plan. Crate-internal on purpose: a plan is only ever produced by `Registry::plan`, which is
    /// what makes "no plan" a distinct value rather than an `argv` with nothing in it.
    pub(crate) fn new(tool: String, argv: Vec<String>, prerequisites: Vec<String>) -> Self {
        Self {
            tool,
            argv,
            prerequisites,
        }
    }

    /// The tool whose plan this is, spelled as the registry declares it.
    #[must_use]
    pub fn tool(&self) -> &str {
        &self.tool
    }

    /// The words, in the order the template emits them.
    ///
    /// Never empty: a document whose template could expand to nothing is refused when it is loaded.
    #[must_use]
    pub fn argv(&self) -> &[String] {
        &self.argv
    }

    /// The arguments the plan establishes: every argument the request supplied, in establishment order.
    ///
    /// This is the declaration order rather than the request order, and it includes arguments that declare
    /// no prerequisite of their own - the list is the order to establish the whole request in, not only the
    /// pairs that carry an edge. The order comes from the `after` edges with the argument's name as
    /// tie-break, computed once at load and filtered to the arguments this plan uses. Two requests that
    /// supply the same arguments in different orders have the same prerequisites.
    #[must_use]
    pub fn prerequisites(&self) -> &[String] {
        &self.prerequisites
    }

    /// The plan as one ASCII line, for a log or a diff.
    ///
    /// Every word in a plan is a printable ASCII token, so the rendering needs no quoting and two plans are
    /// equal exactly when their renderings are.
    #[must_use]
    pub fn render(&self) -> String {
        format!(
            "plan {} tool={} prerequisites=[{}] argv=[{}]",
            PLAN_SCHEMA,
            self.tool,
            self.prerequisites.join(" "),
            self.argv.join(" ")
        )
    }
}

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render())
    }
}
