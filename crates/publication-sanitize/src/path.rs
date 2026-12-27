//! A path inside a tree: relative, ASCII, forward slashes, no way out.

use std::fmt;

use crate::refusal::Refusal;

/// A path inside a tree.
///
/// A path is the only thing this crate compares between the private tree and the public one, so it
/// is validated once, at construction, and every comparison afterwards is between two values already
/// known to be relative, ASCII and free of `..`. A path that is empty, absolute, that carries a `.`
/// or `..` segment, that contains a backslash or a control byte, or that ends with a separator is
/// refused rather than normalised: normalising is how `/etc/passwd` becomes `etc/passwd` and the
/// caller stops noticing that a private tree tried to write outside itself.
///
/// Ordering is byte order of the path, which is what makes the built tree, the report and the list of
/// findings independent of the order the caller presented its files in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TreePath(String);

impl TreePath {
    /// Validate a path.
    ///
    /// # Errors
    ///
    /// [`Refusal::BadPath`] for every shape listed on the type.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        if text.is_empty() {
            return Err(Refusal::BadPath {
                path: text.to_owned(),
                problem: "a path cannot be empty",
            });
        }
        if !text.is_ascii() {
            return Err(Refusal::BadPath {
                path: text.to_owned(),
                problem: "a path is ASCII",
            });
        }
        if text.starts_with('/') {
            return Err(Refusal::BadPath {
                path: text.to_owned(),
                problem: "a path is relative to the tree root, not absolute",
            });
        }
        if text.contains('\\') {
            return Err(Refusal::BadPath {
                path: text.to_owned(),
                problem: "a path separates segments with '/'",
            });
        }
        if text.ends_with('/') {
            return Err(Refusal::BadPath {
                path: text.to_owned(),
                problem: "a path cannot end with a separator",
            });
        }
        for segment in text.split('/') {
            if segment.is_empty() {
                return Err(Refusal::BadPath {
                    path: text.to_owned(),
                    problem: "a path cannot contain an empty segment",
                });
            }
            if segment == "." || segment == ".." {
                return Err(Refusal::BadPath {
                    path: text.to_owned(),
                    problem: "a path cannot carry a relative segment",
                });
            }
            if segment.bytes().any(|byte| byte.is_ascii_control()) {
                return Err(Refusal::BadPath {
                    path: text.to_owned(),
                    problem: "a path cannot contain a control byte",
                });
            }
        }
        Ok(Self(text.to_owned()))
    }

    /// The path as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this path is the entry itself or sits below it.
    ///
    /// An allow-list entry names either one file or a directory, and in a tree with no filesystem
    /// there is no other way to tell them apart than by whether a path sits under it. The comparison
    /// is on whole segments, so `docs/adr` covers `docs/adr/001.md` and leaves `docs/adrx.md` alone.
    #[must_use]
    pub fn is_within(&self, entry: &Self) -> bool {
        self == entry
            || self
                .0
                .strip_prefix(entry.0.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    }

    /// The path's segments, in order.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }
}

impl fmt::Display for TreePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
