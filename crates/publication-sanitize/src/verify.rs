//! The second pass: what the tree still carries, read from the tree and the rules alone.
//!
//! This is the half that matters. [`verify`] takes a tree and a rule set. It does not take the
//! rewrite's report, the allow-list, the staged tree, or anything else the builder formed an opinion
//! with. A sanitizer that only tests itself is a sanitizer that agrees with its own mistakes, so the
//! only inputs here are the bytes that would ship and the patterns that must not be in them.
//!
//! # Order
//!
//! Findings are sorted by path, then by line, then by kind, then by the matched text. The order is
//! computed from the output, so it does not depend on the order the tree was presented in, on the
//! order the files happened to be visited, or on the order the forbidden patterns were declared. The
//! reference appended findings rule by rule, so which of several leftovers a reviewer saw first
//! depended on the rule list; this crate's answer to "which finding is the refusal" is the same
//! answer every run, and permuting the tree cannot change it.

use crate::path::TreePath;
use crate::refusal::Refusal;
use crate::rules::RuleSet;
use crate::tree::Tree;

/// How much of a matched run a finding carries. A finding is a name and a place, not a copy of the
/// leak: the reference truncated at eighty bytes and so does this.
pub const MAX_MATCHED: usize = 80;

/// How many findings a rendered refusal prints before it stops. The count stays exact; only the list
/// is capped, because a tree that leaks everywhere should not produce a wall of text.
pub const MAX_RENDERED: usize = 10;

/// One forbidden pattern, found in one place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// The forbidden entry's kind.
    pub kind: String,
    /// The forbidden entry's stated reason.
    pub why: String,
    /// The file it was found in.
    pub path: TreePath,
    /// The line it starts on, counting from one.
    pub line: usize,
    /// The text that matched, capped at [`MAX_MATCHED`] characters.
    pub matched: String,
}

impl Finding {
    /// Render the finding the way the reference rendered one.
    #[must_use]
    pub fn render(&self) -> String {
        format!(
            "{}:{} [{}] {}",
            self.path, self.line, self.kind, self.matched
        )
    }
}

/// Scan the tree for anything the rule set forbids.
///
/// Both the published **names** and the published **contents** are scanned. A filename is published
/// text like any other, so a forbidden token in a path - whether inherited from an included file or
/// introduced by a replacement target - is a finding rather than a clean result. A hit on a name is
/// recorded at line `0`, which is where a path sorts ahead of any content hit in the same file.
///
/// The rule set is validated here rather than trusted: a verifier handed a rule set it cannot trust is
/// a verifier that passes for the wrong reason.
///
/// # Errors
///
/// [`Refusal::UnsupportedVersion`], [`Refusal::NoForbiddenPatterns`] or
/// [`Refusal::ForbiddenWithoutStandIn`] from the rule set, or [`Refusal::EmptyTree`] when there is
/// nothing to scan. An empty tree is refused because verifying nothing looks exactly like verifying
/// successfully.
pub fn verify(tree: &Tree, rules: &RuleSet) -> Result<Vec<Finding>, Refusal> {
    rules.validate()?;
    if tree.is_empty() {
        return Err(Refusal::EmptyTree { purpose: "verify" });
    }

    let mut findings: Vec<Finding> = Vec::new();
    for path in tree.paths() {
        // The path is published too. A forbidden token in a filename ships just as surely as one in a
        // body, and reading only the bodies means a tree whose file is named after the thing it was
        // meant to hide comes back clean - which is the one outcome this verifier exists to prevent.
        // Both halves of the crate answer to the same rule set, so a name introduced by an allow-list
        // entry or by a replacement target is scanned here like any other text.
        let name = path.as_str();
        for forbidden in rules.forbidden() {
            let mut cursor = 0;
            while let Some(found) = forbidden.pattern().find_from(name, cursor) {
                let matched = name.get(found.start..found.end).unwrap_or("");
                findings.push(Finding {
                    kind: forbidden.kind().to_owned(),
                    why: forbidden.why().to_owned(),
                    path: path.clone(),
                    // A path is not text with lines. Zero marks a hit on the name itself, and it sorts
                    // before any content hit in the same file rather than among them.
                    line: 0,
                    matched: truncate(matched),
                });
                cursor = found.end;
            }
        }
        let Some(text) = tree.get(path) else {
            continue;
        };
        for forbidden in rules.forbidden() {
            let mut cursor = 0;
            while let Some(found) = forbidden.pattern().find_from(text, cursor) {
                let line = text.get(..found.start).map_or(1, |prefix| {
                    prefix.bytes().filter(|byte| *byte == b'\n').count() + 1
                });
                let matched = text.get(found.start..found.end).unwrap_or("");
                findings.push(Finding {
                    kind: forbidden.kind().to_owned(),
                    why: forbidden.why().to_owned(),
                    path: path.clone(),
                    line,
                    matched: truncate(matched),
                });
                cursor = found.end;
            }
        }
    }

    findings.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then(left.line.cmp(&right.line))
            .then(left.kind.cmp(&right.kind))
            .then(left.matched.cmp(&right.matched))
            .then(left.why.cmp(&right.why))
    });
    Ok(findings)
}

/// Cap a matched run without splitting a character.
fn truncate(matched: &str) -> String {
    matched.chars().take(MAX_MATCHED).collect()
}
