//! Branch rules: a declared set or pattern of branch names, and what may be written through it.

use crate::error::{ConfigError, require, unique};

/// Whether a branch rule demands the review token.
///
/// A protected rule is the one a policy designates for review -- the branch a change lands on when
/// it has been approved. The designation is a declaration of the rule's, so which branch is
/// protected is the operator's data and not this crate's opinion: nothing here knows a branch name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protection {
    /// Anyone the grant admits may write through it, with no token.
    Open,
    /// A write is permitted only when the request carries the policy's review token.
    Protected,
}

impl Protection {
    /// The contract spelling: `"open"` or `"protected"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Protected => "protected",
        }
    }

    /// Whether the rule demands the review token.
    #[must_use]
    pub const fn is_protected(self) -> bool {
        matches!(self, Self::Protected)
    }
}

/// One segment of a branch pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    /// Exactly `*`: one branch-name segment, whatever it is.
    Any,
    /// A literal segment, compared exactly.
    Literal(String),
}

/// The segments of a branch name, or `None` when it is not a well formed branch name.
///
/// A branch name carries no whitespace, no empty segment, no `.` or `..` segment, and does not
/// begin with `-`. A name that fails this is matched by no pattern and is refused as an unknown
/// branch rather than compared loosely.
pub(crate) fn branch_segments(name: &str) -> Option<Vec<&str>> {
    if name.is_empty() || name.starts_with('-') || name.chars().any(char::is_whitespace) {
        return None;
    }
    let mut segments = Vec::new();
    for segment in name.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
        segments.push(segment);
    }
    Some(segments)
}

/// A branch name, or a pattern for a set of them.
///
/// The grammar is deliberately tiny, so that what a pattern matches is visible in the pattern:
/// segments joined by `/`, where a segment is either literal or exactly `*`, and `*` matches
/// exactly one segment. There is no partial wildcard (`feat*`), no recursion (`**`) and no
/// character class, because a fuzzy branch match is a rule nobody reviewed. A pattern that is not
/// in the grammar is refused when the policy is built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchPattern {
    source: String,
    segments: Vec<Segment>,
}

impl BranchPattern {
    /// A pattern, compiled from what the rule wrote down.
    ///
    /// # Errors
    /// [`ConfigError::InvalidPattern`] for an empty pattern, padding, an empty or traversing
    /// segment, a segment beginning with `-`, or a `*` that is not a whole segment.
    pub fn parse(rule: &str, pattern: &str) -> Result<Self, ConfigError> {
        let refused = || ConfigError::InvalidPattern {
            rule: rule.to_owned(),
            pattern: pattern.to_owned(),
        };
        if pattern.trim() != pattern {
            return Err(refused());
        }
        let mut segments = Vec::new();
        for segment in pattern.split('/') {
            if segment.is_empty()
                || segment == "."
                || segment == ".."
                || segment.starts_with('-')
                || segment.chars().any(char::is_whitespace)
            {
                return Err(refused());
            }
            if segment == "*" {
                segments.push(Segment::Any);
                continue;
            }
            if segment.contains('*') {
                return Err(refused());
            }
            segments.push(Segment::Literal(segment.to_owned()));
        }
        if segments.is_empty() {
            return Err(refused());
        }
        Ok(Self {
            source: pattern.to_owned(),
            segments,
        })
    }

    /// The pattern as the policy declared it.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Whether the pattern names one branch rather than a set of them.
    #[must_use]
    pub fn is_literal(&self) -> bool {
        self.segments
            .iter()
            .all(|segment| matches!(segment, Segment::Literal(_)))
    }

    /// Whether a branch name is one of the names this pattern declares.
    #[must_use]
    pub fn matches(&self, branch: &str) -> bool {
        let Some(segments) = branch_segments(branch) else {
            return false;
        };
        if segments.len() != self.segments.len() {
            return false;
        }
        self.segments
            .iter()
            .zip(segments)
            .all(|(declared, actual)| match declared {
                Segment::Any => true,
                Segment::Literal(literal) => literal.as_str() == actual,
            })
    }
}

/// A declared route: the branch names it covers, the families writable through it, and whether it
/// is the branch a change has to be reviewed to land on.
///
/// A rule is the "via which branches" half of the decision. A write through a branch rule needs
/// three things that name it: a grant that lists the rule, a request whose branch the rule matches,
/// and a family the rule declares writable. Any of the three missing is a refusal, so a rule can
/// narrow what a grant allows but never widen it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchRule {
    name: String,
    patterns: Vec<BranchPattern>,
    writable: Vec<String>,
    protection: Protection,
}

impl BranchRule {
    /// A branch rule.
    ///
    /// # Errors
    /// [`ConfigError::EmptyField`] or [`ConfigError::Padded`] for a bad rule name,
    /// [`ConfigError::EmptyList`] for no pattern or no writable family,
    /// [`ConfigError::DuplicateListEntry`] for a repeated pattern or family,
    /// [`ConfigError::InvalidPattern`] for a pattern outside the grammar, and
    /// [`ConfigError::InvalidName`] for a writable family name that is not one.
    pub fn new(
        name: &str,
        patterns: &[&str],
        writable: &[&str],
        protection: Protection,
    ) -> Result<Self, ConfigError> {
        let name = require(name, "branch rule name")?;
        if patterns.is_empty() {
            return Err(ConfigError::EmptyList {
                what: "branch patterns",
            });
        }
        let mut compiled = Vec::new();
        for pattern in patterns {
            compiled.push(BranchPattern::parse(name, pattern)?);
        }
        let mut sources: Vec<String> = Vec::new();
        for pattern in &compiled {
            for source in &sources {
                if source == &pattern.source {
                    return Err(ConfigError::DuplicateListEntry {
                        what: "branch pattern",
                        entry: pattern.source.clone(),
                    });
                }
            }
            sources.push(pattern.source.clone());
        }
        if writable.is_empty() {
            return Err(ConfigError::EmptyList {
                what: "writable families",
            });
        }
        let mut families = Vec::new();
        for family in writable {
            families.push(require(family, "writable family")?.to_owned());
        }
        unique(&families, "writable family")?;
        Ok(Self {
            name: name.to_owned(),
            patterns: compiled,
            writable: families,
            protection,
        })
    }

    /// The name a grant references this rule by.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The branch names and patterns this rule declares.
    pub fn patterns(&self) -> impl Iterator<Item = &str> {
        self.patterns.iter().map(BranchPattern::source)
    }

    /// The families this rule declares writable through it.
    pub fn writable(&self) -> impl Iterator<Item = &str> {
        self.writable.iter().map(String::as_str)
    }

    /// Whether this rule demands the review token.
    #[must_use]
    pub const fn protection(&self) -> Protection {
        self.protection
    }

    /// Whether this rule demands the review token.
    #[must_use]
    pub const fn is_protected(&self) -> bool {
        self.protection.is_protected()
    }

    /// Whether a branch name is one this rule declares.
    #[must_use]
    pub fn matches(&self, branch: &str) -> bool {
        self.patterns.iter().any(|pattern| pattern.matches(branch))
    }

    /// Whether this rule declares a family writable through it.
    #[must_use]
    pub fn permits_family(&self, family: &str) -> bool {
        self.writable.iter().any(|declared| declared == family)
    }

    /// The branch names this rule spells out literally, for the overlap check.
    pub(crate) fn literal_names(&self) -> impl Iterator<Item = &str> {
        self.patterns
            .iter()
            .filter(|pattern| pattern.is_literal())
            .map(BranchPattern::source)
    }
}
