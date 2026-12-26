//! A path scope: where a grant reaches, compared segment by segment.

use crate::error::ConfigError;

/// The segments of a path, or `None` when the path carries an empty, `.` or `..` segment.
///
/// Leading and trailing slashes are ignored, because a scope reads naturally with them, but an
/// empty segment inside the path is not: `a//b` and `a/../b` name something other than what they
/// appear to, and a comparison that quietly folded them would be a comparison that let a write
/// through.
pub(crate) fn path_segments(path: &str) -> Option<Vec<&str>> {
    let trimmed = path.trim_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let mut segments = Vec::new();
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
        segments.push(segment);
    }
    Some(segments)
}

/// A subtree a grant reaches, declared as data.
///
/// A scope covers the path it names and everything under it, on segment boundaries: `src/gen`
/// covers `src/gen/main.rs` and does not cover `src/generator.rs`. The comparison is on segments,
/// never on a string prefix, so a scope cannot be widened by a name that merely starts the same
/// way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    source: String,
    segments: Vec<String>,
}

impl Scope {
    /// A scope.
    ///
    /// # Errors
    /// [`ConfigError::EmptyField`] for an empty scope, and [`ConfigError::InvalidName`] for one
    /// with an empty, `.` or `..` segment -- a scope is a subtree, and a traversing one names a
    /// subtree nobody declared.
    pub fn parse(scope: &str) -> Result<Self, ConfigError> {
        let trimmed = scope.trim();
        let Some(segments) = path_segments(trimmed) else {
            return Err(ConfigError::InvalidName {
                what: "path scope",
                value: scope.to_owned(),
            });
        };
        Ok(Self {
            source: trimmed.trim_matches('/').to_owned(),
            segments: segments.into_iter().map(str::to_owned).collect(),
        })
    }

    /// The scope as it was declared, without its surrounding slashes.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Whether a path sits inside this scope, on segment boundaries.
    ///
    /// A path with an empty or traversing segment is covered by nothing, which is a deny.
    #[must_use]
    pub fn covers(&self, path: &str) -> bool {
        let Some(segments) = path_segments(path) else {
            return false;
        };
        segments.len() >= self.segments.len()
            && self
                .segments
                .iter()
                .zip(&segments)
                .all(|(declared, actual)| declared.as_str() == *actual)
    }
}
