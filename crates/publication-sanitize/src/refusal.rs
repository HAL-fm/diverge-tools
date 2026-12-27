//! Why this crate declined to act.
//!
//! Every refusal carries a stable [`code`](Refusal::code), because a caller routes on it: the
//! reference was a command line whose exit codes separated "could not run" (2) from "found
//! something" (1), and a library caller needs that split without a process exit in the middle of it.
//! [`Refusal::is_blocking`](Refusal::is_blocking) is that distinction, stated once.
//!
//! A refusal is never a warning. A rule set that cannot apply, an allow-list that names nothing, a
//! path that walks out of the tree, a forbidden pattern nobody rewrites: each of them stops the run
//! before a tree is published, because the alternative is a tree that looks sanitised and is not.

use std::fmt;

/// Why a rule set, an allow-list, a build or a verification was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A tree path is not one this crate carries.
    BadPath {
        /// The text that was refused.
        path: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A versioned document declares a version this crate does not implement.
    UnsupportedVersion {
        /// Which document it was.
        document: &'static str,
        /// The version it declared.
        version: u32,
    },
    /// A pattern spec names a kind of pattern this crate cannot match.
    UnknownPattern {
        /// The spec that was refused.
        spec: String,
    },
    /// A pattern spec is of a known kind but is malformed.
    BadPattern {
        /// The spec that was refused.
        spec: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A stand-in spec is malformed, or names a group the pattern does not capture.
    BadStandIn {
        /// The spec that was refused.
        spec: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A stand-in refers to a capture group the pattern does not have.
    UnboundGroup {
        /// The group that was referenced, one-based.
        group: u8,
        /// How many groups the pattern captures.
        captures: usize,
    },
    /// A rule or forbidden entry carries a kind that is not a usable label.
    BadKind {
        /// The kind that was refused.
        kind: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A forbidden pattern that no rewrite rule covers: nothing stands in for it.
    ///
    /// This is the structural form of "a forbidden pattern with no stand-in". A pattern the rewrite
    /// pass never fires on can only be satisfied by deleting the text, so a publication that carries
    /// it either fails on every tree or ships a leak.
    ForbiddenWithoutStandIn {
        /// The forbidden entry's kind.
        kind: String,
        /// The pattern, in its spec form.
        pattern: String,
    },
    /// A rule set with nothing to look for: a verifier that cannot fail is not a verifier.
    NoForbiddenPatterns,
    /// An allow-list that names nothing. An empty allow-list publishes nothing, which is not a
    /// sanitised tree.
    EmptyAllowList,
    /// The allow-list was honoured and produced no files.
    EmptyPublication,
    /// An allow-list entry, or a replacement's source, is not in the private tree.
    MissingInput {
        /// The path that is not there.
        path: String,
    },
    /// Two producers claimed one output path, so which one wins would depend on the order they were
    /// presented in.
    DuplicateTarget {
        /// The contested output path.
        path: String,
    },
    /// A replacement writes to a path the allow-list excludes.
    ExcludedTarget {
        /// The excluded output path.
        path: String,
    },
    /// There was nothing to stage or nothing to verify.
    EmptyTree {
        /// What was being attempted.
        purpose: &'static str,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// These are the strings a consumer routes on and a log line carries. They do not change between
    /// versions of a minor release; a new refusal gets a new code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::BadPath { .. } => "bad_path",
            Self::UnsupportedVersion { .. } => "unsupported_version",
            Self::UnknownPattern { .. } => "unknown_pattern",
            Self::BadPattern { .. } => "bad_pattern",
            Self::BadStandIn { .. } => "bad_stand_in",
            Self::UnboundGroup { .. } => "unbound_group",
            Self::BadKind { .. } => "bad_kind",
            Self::ForbiddenWithoutStandIn { .. } => "forbidden_without_stand_in",
            Self::NoForbiddenPatterns => "no_forbidden_patterns",
            Self::EmptyAllowList => "empty_allow_list",
            Self::EmptyPublication => "empty_publication",
            Self::MissingInput { .. } => "missing_input",
            Self::DuplicateTarget { .. } => "duplicate_target",
            Self::ExcludedTarget { .. } => "excluded_target",
            Self::EmptyTree { .. } => "empty_tree",
        }
    }

    /// Whether this refusal blocks the run rather than reporting on it.
    ///
    /// Every refusal this crate raises blocks the run, so this is always true. It exists because the
    /// reference's two exit codes both meant "no publication", and a caller that maps a refusal onto
    /// a status needs one place to read that from rather than a match of its own.
    #[must_use]
    pub const fn is_blocking(&self) -> bool {
        true
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadPath { path, problem } => {
                write!(f, "tree path {path:?} is refused: {problem}")
            }
            Self::UnsupportedVersion { document, version } => write!(
                f,
                "{document} version {version} is not the version this crate implements"
            ),
            Self::UnknownPattern { spec } => write!(
                f,
                "rule pattern {spec:?} names a kind this crate does not match; \
                 use word:, prefixed:, address: or subdomain:"
            ),
            Self::BadPattern { spec, problem } => {
                write!(f, "rule pattern {spec:?} is refused: {problem}")
            }
            Self::BadStandIn { spec, problem } => {
                write!(f, "stand-in {spec:?} is refused: {problem}")
            }
            Self::UnboundGroup { group, captures } => write!(
                f,
                "stand-in refers to capture group {group} but the pattern captures {captures}"
            ),
            Self::BadKind { kind, problem } => {
                write!(f, "rule kind {kind:?} is refused: {problem}")
            }
            Self::ForbiddenWithoutStandIn { kind, pattern } => write!(
                f,
                "forbidden pattern {pattern:?} ({kind}) has no stand-in: no rewrite rule covers it, \
                 so publishing cannot make it unreachable"
            ),
            Self::NoForbiddenPatterns => f.write_str(
                "the rule set carries no forbidden pattern, so verification would pass anything",
            ),
            Self::EmptyAllowList => {
                f.write_str("the allow-list names nothing; an empty allow-list publishes nothing")
            }
            Self::EmptyPublication => f.write_str(
                "the allow-list was honoured and produced no files, which is not a publication",
            ),
            Self::MissingInput { path } => {
                write!(f, "the allow-list names {path:?}, which is not in the tree")
            }
            Self::DuplicateTarget { path } => write!(
                f,
                "two producers claim {path:?}; which one wins would depend on the order they arrived in"
            ),
            Self::ExcludedTarget { path } => {
                write!(
                    f,
                    "a replacement writes to {path:?}, which the allow-list excludes"
                )
            }
            Self::EmptyTree { purpose } => write!(f, "there is nothing to {purpose}"),
        }
    }
}

impl std::error::Error for Refusal {}
