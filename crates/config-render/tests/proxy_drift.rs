//! The proxy gate's comparison rules: documents, not bytes; numbers by value; strings distinct.
//!
//! The reference compared parsed YAML with Python's `==`, so `20` and `20.0` were equal and `'20'` was
//! not. Both rules are stated here and pinned, and a missing live file is drift rather than silence.

mod common;

use std::collections::BTreeMap;

use config_render::{
    RenderedFile, Value, Verdict, document_diff, json, proxy_drift, proxy_drift_of,
};

fn routes() -> RenderedFile {
    RenderedFile {
        path: "dynamic/routes.yaml".to_owned(),
        document: json::parse(
            r#"{"http": {"routers": {"web": {"priority": 20, "rule": "Host(`a.example.test`)"}}}}"#,
        )
        .expect("a document"),
    }
}

fn live_with(document: &str) -> BTreeMap<String, Value> {
    let mut live = BTreeMap::new();
    live.insert(
        "dynamic/routes.yaml".to_owned(),
        json::parse(document).expect("a document"),
    );
    live
}

#[test]
fn a_number_and_its_float_are_not_drift() {
    let files = [routes()];
    let live = live_with(
        r#"{"http": {"routers": {"web": {"priority": 20.0, "rule": "Host(`a.example.test`)"}}}}"#,
    );
    assert_eq!(proxy_drift_of(&files, &live).verdict(), Verdict::InSync);
}

#[test]
fn a_string_where_a_number_belongs_is_drift() {
    let files = [routes()];
    let live = live_with(
        r#"{"http": {"routers": {"web": {"priority": "20", "rule": "Host(`a.example.test`)"}}}}"#,
    );
    let report = proxy_drift_of(&files, &live);
    assert_eq!(report.verdict(), Verdict::Drift);
    assert!(report.text().contains("+"), "{}", report.text());
}

#[test]
fn key_order_and_formatting_are_not_drift() {
    let files = [routes()];
    let live = live_with(
        "{\n  \"http\": {\n    \"routers\": {\n      \"web\": {\n        \"rule\": \"Host(`a.example.test`)\",\n        \"priority\": 20\n      }\n    }\n  }\n}",
    );
    assert_eq!(proxy_drift_of(&files, &live).verdict(), Verdict::InSync);
}

#[test]
fn a_missing_live_file_is_drift_and_names_the_path() {
    let files = [routes()];
    let report = proxy_drift_of(&files, &BTreeMap::new());
    assert_eq!(report.verdict(), Verdict::Drift);
    assert_eq!(report.text(), "missing: dynamic/routes.yaml");
}

#[test]
fn an_extra_live_file_is_not_drift() {
    // The gate compares what the records render. A file the records do not own is not this crate's
    // claim to make: removing it is the caller's decision, and refusing to report drift for it keeps
    // the gate's statement exactly "the records render what is live".
    let files = [routes()];
    let mut live = live_with(
        r#"{"http": {"routers": {"web": {"priority": 20, "rule": "Host(`a.example.test`)"}}}}"#,
    );
    live.insert("dynamic/other.yaml".to_owned(), Value::Null);
    assert_eq!(proxy_drift_of(&files, &live).verdict(), Verdict::InSync);
}

#[test]
fn a_document_diff_names_the_key_and_both_values() {
    let left = json::parse(r#"{"a": {"b": 1}}"#).expect("a document");
    let right = json::parse(r#"{"a": {"b": 2}}"#).expect("a document");
    let diff = document_diff(&left, &right, "dynamic/routes.yaml");
    assert!(diff.starts_with("--- live/dynamic/routes.yaml"));
    assert!(diff.contains("+    \"b\": 2"));
    assert!(diff.contains("-    \"b\": 1"));
}

#[test]
fn a_whole_rendered_tree_reports_every_file_that_differs() {
    let render = config_render::proxy::render(
        &common::proxy_deployment(),
        &common::profile(),
        &common::purpose_with(common::platform_ingress()),
    )
    .expect("a render");
    let report = proxy_drift(&render, &BTreeMap::new());
    assert_eq!(report.surfaces.len(), render.files.len());
    assert!(
        report
            .surfaces
            .iter()
            .all(|surface| surface.detail.starts_with("missing: "))
    );
}

#[test]
fn the_documents_compare_as_values_across_a_round_trip() {
    let file = routes();
    let text = json::write(&file.document);
    let parsed = json::parse(&text).expect("a document");
    assert_eq!(parsed, file.document);
    let mut live = BTreeMap::new();
    live.insert(file.path.clone(), parsed);
    assert_eq!(proxy_drift_of(&[file], &live).verdict(), Verdict::InSync);
}
