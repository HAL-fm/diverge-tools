//! The resolver configuration gate: directives, not bytes, and a diff that says which line moved.
//!
//! A rendered resolver configuration and the one a resolver is serving are compared as *directives*:
//! every non-blank line that does not begin with `#`, stripped of indentation. Comments and blank
//! lines are not drift; everything else is.
//!
//! Two classes of directive are compared differently, because a resolver treats them differently:
//!
//! - record directives (`local-data:` and `local-data-ptr:`) are a set: the order they appear in
//!   changes nothing, so they are compared sorted, as a multiset;
//! - every other directive is structural and compared in order. Access control is first-match, so a
//!   reordered rule is a different policy even when the set is the same.
//!
//! The report is the unified diff of the structural directives followed by the unified diff of the
//! sorted records. A whole-line comment is not drift; a trailing `#` comment *is*, because the
//! crate's own renderer never emits one, so a value that carries one reached the file from
//! somewhere else. Stripping trailing comments outside quotes would mean shipping a quoting lexer
//! for a file format the crate does not otherwise parse, and a lexer that disagreed with the
//! resolver about quoting would be a gate that reports drift nobody can fix.

use crate::error::DriftReport;

/// Every directive in `text`: non-blank, not a whole-line comment, stripped.
#[must_use]
pub fn directives(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// The listening interfaces a configuration declares, in order.
#[must_use]
pub fn interfaces(text: &str) -> Vec<String> {
    directives(text)
        .into_iter()
        .filter(|line| line.starts_with("interface:"))
        .collect()
}

/// Split a configuration into (structural directives, record directives).
#[must_use]
pub fn split(text: &str) -> (Vec<String>, Vec<String>) {
    let mut structural = Vec::new();
    let mut records = Vec::new();
    for line in directives(text) {
        if line.starts_with("local-data:") || line.starts_with("local-data-ptr:") {
            records.push(line);
        } else {
            structural.push(line);
        }
    }
    (structural, records)
}

/// The difference between a live configuration and a rendered one, `""` when there is none.
#[must_use]
pub fn diff_text(live: &str, rendered: &str) -> String {
    let (live_structural, live_records) = split(live);
    let (rendered_structural, rendered_records) = split(rendered);
    let mut parts: Vec<String> = Vec::new();
    if live_structural != rendered_structural {
        parts.push(unified_diff(
            &live_structural,
            &rendered_structural,
            "live",
            "rendered",
            3,
        ));
    }
    let mut live_sorted = live_records;
    let mut rendered_sorted = rendered_records;
    live_sorted.sort_unstable();
    rendered_sorted.sort_unstable();
    if live_sorted != rendered_sorted {
        parts.push(unified_diff(
            &live_sorted,
            &rendered_sorted,
            "live records",
            "rendered records",
            3,
        ));
    }
    parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The gate: a report that is in sync when the directives agree.
#[must_use]
pub fn dns_drift(live: &str, rendered: &str) -> DriftReport {
    let difference = diff_text(live, rendered);
    if difference.is_empty() {
        DriftReport::in_sync()
    } else {
        DriftReport::surface("configuration", difference)
    }
}

/// One line of an edit script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operation {
    Equal,
    Delete,
    Insert,
}

impl Operation {
    const fn prefix(self) -> char {
        match self {
            Self::Equal => ' ',
            Self::Delete => '-',
            Self::Insert => '+',
        }
    }
}

/// A unified diff with `context` lines around each hunk.
///
/// The longest common subsequence is computed directly while the inputs are small enough for the
/// table to be bounded; above that the two sides are reported as one replaced block, which is still
/// a true statement about the difference and keeps the allocation bounded.
#[must_use]
pub fn unified_diff(
    old: &[String],
    new: &[String],
    from: &str,
    to: &str,
    context: usize,
) -> String {
    if old == new {
        return String::new();
    }
    let mut diff: Vec<(Operation, String)> = Vec::new();
    let mut left = 0;
    let mut right = 0;
    for operation in edit_script(old, new) {
        match operation {
            Operation::Equal => {
                if let Some(line) = old.get(left) {
                    diff.push((Operation::Equal, line.clone()));
                }
                left += 1;
                right += 1;
            }
            Operation::Delete => {
                if let Some(line) = old.get(left) {
                    diff.push((Operation::Delete, line.clone()));
                }
                left += 1;
            }
            Operation::Insert => {
                if let Some(line) = new.get(right) {
                    diff.push((Operation::Insert, line.clone()));
                }
                right += 1;
            }
        }
    }

    let mut out = format!("--- {from}\n+++ {to}\n");
    let mut index = 0;
    while index < diff.len() {
        if diff.get(index).map(|(operation, _)| *operation) == Some(Operation::Equal) {
            index += 1;
            continue;
        }
        let mut end = index;
        while end < diff.len() {
            if diff.get(end).map(|(operation, _)| *operation) == Some(Operation::Equal) {
                let mut look = end;
                while look < diff.len()
                    && diff.get(look).map(|(operation, _)| *operation) == Some(Operation::Equal)
                {
                    look += 1;
                }
                if look < diff.len() && look.saturating_sub(end) <= context.saturating_mul(2) {
                    end = look;
                    continue;
                }
                break;
            }
            end += 1;
        }
        let start = index.saturating_sub(context);
        let finish = end.saturating_add(context).min(diff.len());
        out.push_str(&hunk_header(&diff, start, finish));
        for (operation, line) in diff.get(start..finish).unwrap_or(&[]) {
            out.push(operation.prefix());
            out.push_str(line);
            out.push('\n');
        }
        index = finish.max(index.saturating_add(1));
    }
    out.trim_end_matches('\n').to_owned()
}

fn hunk_header(diff: &[(Operation, String)], start: usize, finish: usize) -> String {
    let mut old_line = 1;
    let mut new_line = 1;
    for (operation, _) in diff.get(..start).unwrap_or(&[]) {
        match operation {
            Operation::Equal => {
                old_line += 1;
                new_line += 1;
            }
            Operation::Delete => old_line += 1,
            Operation::Insert => new_line += 1,
        }
    }
    let mut old_count = 0;
    let mut new_count = 0;
    for (operation, _) in diff.get(start..finish).unwrap_or(&[]) {
        match operation {
            Operation::Equal => {
                old_count += 1;
                new_count += 1;
            }
            Operation::Delete => old_count += 1,
            Operation::Insert => new_count += 1,
        }
    }
    format!("@@ -{old_line},{old_count} +{new_line},{new_count} @@\n")
}

fn edit_script(old: &[String], new: &[String]) -> Vec<Operation> {
    let rows = old.len();
    let columns = new.len();
    if rows.saturating_mul(columns) > 250_000 {
        let mut operations = vec![Operation::Delete; rows];
        operations.extend(vec![Operation::Insert; columns]);
        return operations;
    }
    let width = columns.saturating_add(1);
    let mut table = vec![0_u32; rows.saturating_add(1).saturating_mul(width)];
    for row in (0..rows).rev() {
        for column in (0..columns).rev() {
            let index = row.saturating_mul(width).saturating_add(column);
            let value = if old.get(row) == new.get(column) {
                table
                    .get(
                        row.saturating_add(1)
                            .saturating_mul(width)
                            .saturating_add(column + 1),
                    )
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(1)
            } else {
                let down = table
                    .get(
                        row.saturating_add(1)
                            .saturating_mul(width)
                            .saturating_add(column),
                    )
                    .copied()
                    .unwrap_or(0);
                let right = table
                    .get(row.saturating_mul(width).saturating_add(column + 1))
                    .copied()
                    .unwrap_or(0);
                down.max(right)
            };
            if let Some(slot) = table.get_mut(index) {
                *slot = value;
            }
        }
    }
    let mut operations = Vec::new();
    let mut row = 0;
    let mut column = 0;
    while row < rows && column < columns {
        if old.get(row) == new.get(column) {
            operations.push(Operation::Equal);
            row += 1;
            column += 1;
        } else {
            let down = table
                .get(
                    row.saturating_add(1)
                        .saturating_mul(width)
                        .saturating_add(column),
                )
                .copied()
                .unwrap_or(0);
            let right = table
                .get(row.saturating_mul(width).saturating_add(column + 1))
                .copied()
                .unwrap_or(0);
            if down >= right {
                operations.push(Operation::Delete);
                row += 1;
            } else {
                operations.push(Operation::Insert);
                column += 1;
            }
        }
    }
    while row < rows {
        operations.push(Operation::Delete);
        row += 1;
    }
    while column < columns {
        operations.push(Operation::Insert);
        column += 1;
    }
    operations
}

#[cfg(test)]
mod tests {
    use super::{diff_text, directives, dns_drift, interfaces, split, unified_diff};

    #[test]
    fn comments_and_blank_lines_are_not_directives() {
        let with = "# a comment\nserver:\n  port: 53\n\n";
        let without = "server:\n  port: 53\n";
        assert_eq!(directives(with), directives(without));
        assert_eq!(diff_text(with, without), "");
    }

    #[test]
    fn a_reordered_access_control_rule_is_drift_and_a_reordered_record_is_not() {
        let first = "access-control: a allow\naccess-control: b refuse\nlocal-data: \"x\"\nlocal-data: \"y\"\n";
        let reordered_rules = "access-control: b refuse\naccess-control: a allow\nlocal-data: \"y\"\nlocal-data: \"x\"\n";
        assert!(diff_text(first, reordered_rules).contains("access-control"));
        let more_records = "access-control: a allow\naccess-control: b refuse\nlocal-data: \"x\"\nlocal-data: \"y\"\nlocal-data: \"z\"\n";
        assert!(diff_text(first, more_records).contains("local-data"));
    }

    #[test]
    fn the_split_names_records_and_structure() {
        let (structural, records) = split("server:\nlocal-data: \"a\"\nlocal-data-ptr: \"b\"\n");
        assert_eq!(structural, ["server:"]);
        assert_eq!(records.len(), 2);
        assert_eq!(
            interfaces("interface: 192.0.2.1\ninterface: 192.0.2.2\n").len(),
            2
        );
    }

    #[test]
    fn a_rendered_configuration_is_in_sync_with_itself() {
        let text = "# c\nserver:\n  port: 53\nview:\n  name: \"a\"\n  local-data: \"x\"\n";
        assert!(!dns_drift(text, text).is_drift());
        let reindented = "server:\n        port: 53\nview:\nname: \"a\"\nlocal-data: \"x\"\n";
        assert!(!dns_drift(text, reindented).is_drift());
    }

    #[test]
    fn a_diff_names_the_line_that_changed_and_keeps_its_context() {
        let old: Vec<String> = (0..6).map(|index| format!("line {index}")).collect();
        let mut new = old.clone();
        new[3] = "line 3 changed".to_owned();
        let diff = unified_diff(&old, &new, "live", "rendered", 1);
        assert!(diff.starts_with("--- live\n+++ rendered\n"));
        assert!(diff.contains("-line 3\n"));
        assert!(diff.contains("+line 3 changed\n"));
        assert!(diff.contains(" line 2\n"));
        assert!(diff.contains(" line 4"), "{diff}");
        assert!(!diff.contains(" line 1\n"), "{diff}");
        assert!(!diff.contains("line 0"));
    }
}
