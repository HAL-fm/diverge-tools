//! A declaration that is refused where it is written, before any request uses it.

use std::fmt;

/// Why a declared value -- a scoring rule, an answer requirement, a direction, a shape -- was
/// refused.
///
/// One type with a stable [`code`](Self::code), because the caller's question is the same for every
/// declaration: this value is not one this crate can hold, and here is what is wrong with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclarationError {
    code: &'static str,
    problem: &'static str,
}

impl DeclarationError {
    pub(crate) const fn new(code: &'static str, problem: &'static str) -> Self {
        Self { code, problem }
    }

    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.code
    }

    /// What was wrong with the declaration.
    #[must_use]
    pub const fn problem(&self) -> &'static str {
        self.problem
    }
}

impl fmt::Display for DeclarationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.problem)
    }
}

impl std::error::Error for DeclarationError {}
