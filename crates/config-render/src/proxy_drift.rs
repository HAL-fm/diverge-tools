//! The proxy gate: each rendered document against the live document at the same path.
//!
//! Comments, key order, indentation and scalar style do not matter, because both sides are compared
//! as parsed documents ([`crate::value::Value`]). Two rules the crate states because Python's
//! equality made them implicit:
//!
//! - a number is compared by value, so `20` and `20.0` agree;
//! - a string is never equal to a number, so `"20"` and `20` disagree.
//!
//! A rendered file with no live file at its path is drift, and the report says `missing: <path>`:
//! a proxy that has not been given a file yet is not in sync with the records, and a gate that
//! reported it as agreeing would let the first apply silently create configuration nobody reviewed.

use std::collections::BTreeMap;

use crate::drift::unified_diff;
use crate::error::DriftReport;
use crate::json;
use crate::proxy::{ProxyRender, RenderedFile};
use crate::value::Value;

/// Compare every rendered file with the live document at the same path.
///
/// A path absent from `live` is a missing file. The documents are compared as values; a difference
/// is reported as the unified diff of their canonical lines, which names the key that changed.
#[must_use]
pub fn proxy_drift(render: &ProxyRender, live: &BTreeMap<String, Value>) -> DriftReport {
    proxy_drift_of(&render.files, live)
}

/// Compare a file list with a live tree.
#[must_use]
pub fn proxy_drift_of(files: &[RenderedFile], live: &BTreeMap<String, Value>) -> DriftReport {
    let mut report = DriftReport::in_sync();
    for file in files {
        let Some(live_document) = live.get(&file.path) else {
            report.push(file.path.clone(), format!("missing: {}", file.path));
            continue;
        };
        if live_document != &file.document {
            report.push(
                file.path.clone(),
                document_diff(live_document, &file.document, &file.path),
            );
        }
    }
    report
}

/// The difference between two documents, as a unified diff of their canonical lines.
#[must_use]
pub fn document_diff(live: &Value, rendered: &Value, path: &str) -> String {
    let live_lines: Vec<String> = json::write_body(live).lines().map(str::to_owned).collect();
    let rendered_lines: Vec<String> = json::write_body(rendered)
        .lines()
        .map(str::to_owned)
        .collect();
    unified_diff(
        &live_lines,
        &rendered_lines,
        &format!("live/{path}"),
        &format!("rendered/{path}"),
        3,
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::proxy_drift_of;
    use crate::json::parse;
    use crate::proxy::RenderedFile;
    use crate::value::Value;

    fn files() -> Vec<RenderedFile> {
        vec![RenderedFile {
            path: "dynamic/routes.yaml".to_owned(),
            document: parse(r#"{"http": {"routers": {"a": {"priority": 20}}}}"#).expect("a doc"),
        }]
    }

    #[test]
    fn a_rendered_file_is_in_sync_with_itself() {
        let files = files();
        let mut live = BTreeMap::new();
        if let Some(file) = files.first() {
            live.insert(file.path.clone(), file.document.clone());
        }
        assert!(!proxy_drift_of(&files, &live).is_drift());
    }

    #[test]
    fn a_missing_file_is_drift_and_says_which_path() {
        let report = proxy_drift_of(&files(), &BTreeMap::new());
        assert!(report.text().contains("missing: dynamic/routes.yaml"));
    }

    #[test]
    fn a_number_and_its_float_agree_while_a_string_does_not() {
        let files = files();
        let mut live = BTreeMap::new();
        live.insert(
            "dynamic/routes.yaml".to_owned(),
            parse(r#"{"http": {"routers": {"a": {"priority": 20.0}}}}"#).expect("a doc"),
        );
        assert!(!proxy_drift_of(&files, &live).is_drift());
        let mut live = BTreeMap::new();
        live.insert(
            "dynamic/routes.yaml".to_owned(),
            parse(r#"{"http": {"routers": {"a": {"priority": "20"}}}}"#).expect("a doc"),
        );
        let report = proxy_drift_of(&files, &live);
        assert!(report.is_drift());
        assert!(report.text().contains("priority"));
    }

    #[test]
    fn a_difference_is_a_diff_that_names_the_key() {
        let files = files();
        let mut live = BTreeMap::new();
        live.insert(
            "dynamic/routes.yaml".to_owned(),
            parse(r#"{"http": {"routers": {"a": {"priority": 21}}}}"#).expect("a doc"),
        );
        let report = proxy_drift_of(&files, &live);
        assert!(report.text().contains("\"priority\""), "{}", report.text());
        let _: Option<&Value> = None;
    }
}
