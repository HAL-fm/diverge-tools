//! What an argument's value must look like, and what word it contributes to `argv`.

use crate::NoPlan;

/// The shape of an argument's value.
///
/// A shape is a closed set of checks, not a grammar: it says what one `argv` word may be, so that a value
/// cannot smuggle a second word, a switch, or a byte the platform will interpret differently, into a plan
/// that a caller believes is one command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    /// One word of printable ASCII with no spaces and no control characters, and no leading `-`.
    ///
    /// The leading `-` is refused because a value that starts like a switch reads as one to the program
    /// being run, and a plan whose words can change meaning at the far end is not a plan. A caller that
    /// genuinely needs a leading dash supplies it through a program that takes it, not through this shape.
    Token,
    /// One canonical decimal integer: an optional `-` followed by ASCII digits, with no leading zero and no
    /// `-0`.
    ///
    /// Canonical because `007` and `7` are the same number and two spellings of one value make the plan
    /// depend on how the caller spelled it.
    Integer,
    /// A bare switch. The argument is present when the request lists it with an empty value, and the word
    /// the plan emits is `word`.
    ///
    /// The word is data: this crate does not assume every program writes its switches as `--name`, and it
    /// does not derive the switch's spelling from the argument's name, because a derived spelling is a
    /// pattern where the vocabulary wants a declaration.
    Flag {
        /// The word emitted when the argument is supplied.
        word: String,
    },
}

impl Shape {
    /// A bare switch emitting `word`.
    #[must_use]
    pub fn flag(word: impl Into<String>) -> Self {
        Self::Flag { word: word.into() }
    }

    /// Whether the caller supplies a value for this shape, as opposed to merely listing the argument.
    #[must_use]
    pub const fn carries_value(&self) -> bool {
        !matches!(self, Self::Flag { .. })
    }

    /// The shape's name in a registry document.
    #[must_use]
    pub const fn wire_name(&self) -> &'static str {
        match self {
            Self::Token => "token",
            Self::Integer => "integer",
            Self::Flag { .. } => "flag",
        }
    }

    /// The single `argv` word this argument contributes, or the refusal that stops the plan.
    ///
    /// # Errors
    ///
    /// [`NoPlan::EmptyValue`] when a value is required and the request supplied an empty or whitespace-only
    /// one, [`NoPlan::FlagCarriesValue`] when a switch was given a value, or [`NoPlan::ShapeMismatch`] when
    /// the value is not the shape it was declared under.
    pub fn word_for(&self, tool: &str, name: &str, value: &str) -> Result<String, NoPlan> {
        match self {
            Self::Token => {
                if value.trim().is_empty() {
                    return Err(NoPlan::EmptyValue {
                        tool: tool.to_owned(),
                        argument: name.to_owned(),
                    });
                }
                if let Some(detail) = token_problem(value) {
                    return Err(mismatch(tool, name, value, detail));
                }
                Ok(value.to_owned())
            }
            Self::Integer => {
                if value.trim().is_empty() {
                    return Err(NoPlan::EmptyValue {
                        tool: tool.to_owned(),
                        argument: name.to_owned(),
                    });
                }
                if let Some(detail) = integer_problem(value) {
                    return Err(mismatch(tool, name, value, detail));
                }
                Ok(value.to_owned())
            }
            Self::Flag { word } => {
                if value.is_empty() {
                    Ok(word.clone())
                } else {
                    Err(NoPlan::FlagCarriesValue {
                        tool: tool.to_owned(),
                        argument: name.to_owned(),
                        found: value.to_owned(),
                    })
                }
            }
        }
    }
}

/// The first thing wrong with a token value, when something is.
fn token_problem(value: &str) -> Option<&'static str> {
    if !value.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
        return Some("a token is printable ASCII with no spaces and no control characters");
    }
    if value.starts_with('-') {
        return Some("a token does not start with '-': a leading dash reads as a switch");
    }
    None
}

/// The first thing wrong with an integer value, when something is.
fn integer_problem(value: &str) -> Option<&'static str> {
    let digits = value.strip_prefix('-').unwrap_or(value);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Some("an integer is an optional '-' followed by ASCII digits");
    }
    if digits.len() > 1 && digits.starts_with('0') {
        return Some("an integer is canonical decimal, with no leading zeros");
    }
    if value == "-0" {
        return Some("an integer is canonical decimal: -0 is refused for 0");
    }
    None
}

fn mismatch(tool: &str, name: &str, found: &str, detail: &'static str) -> NoPlan {
    NoPlan::ShapeMismatch {
        tool: tool.to_owned(),
        argument: name.to_owned(),
        found: found.to_owned(),
        detail,
    }
}
