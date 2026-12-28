//! The resolver configuration gate, ported from the reference's drift tests.
//!
//! No system change happens here: the crate never installs, reloads or notifies, and these tests only
//! compare text.

mod common;

use config_render::{DriftReport, Verdict, diff_text, directives, dns_drift, interfaces};

// ported: apply_dns.py tests/test_apply_dns.py::test_render_is_in_sync_with_its_own_output
#[test]
fn render_is_in_sync_with_its_own_output() {
    let render = common::resolver_render();
    let report = dns_drift(&render.text, &render.text);
    assert_eq!(report.verdict(), Verdict::InSync);
    assert_eq!(report.surfaces.len(), 0);
}

// ported: apply_dns.py tests/test_apply_dns.py::test_drift_is_reported_and_nonzero
//
// The reference's exit code 2 is the caller's mapping of the verdict; the gate's job is the verdict
// and the text a human reads.
#[test]
fn drift_is_reported_and_the_verdict_is_drift() {
    let render = common::resolver_render();
    let drifted = render.text.replace(
        "local-data: \"web-host.overlay.example. 300 IN A 192.0.2.3\"",
        "local-data: \"web-host.overlay.example. 300 IN A 192.0.2.99\"",
    );
    assert_ne!(drifted, render.text);
    let report = dns_drift(&drifted, &render.text);
    assert_eq!(report.verdict(), Verdict::Drift);
    assert!(report.text().contains("192.0.2.99"));
    assert!(report.text().contains("192.0.2.3"));
}

// ported: apply_dns.py tests/test_apply_dns.py::test_directives_ignore_comments_and_blank_lines
#[test]
fn directives_ignore_comments_and_blank_lines() {
    let with = "# x\nserver:\n  port: 53\n\n";
    let without = "server:\n  port: 53\n";
    assert_eq!(directives(with), directives(without));
    assert_eq!(diff_text(with, without), "");
}

// ported: apply_dns.py tests/test_apply_dns.py::test_notify_uses_hookshot_when_configured
//
// The transport stays with the caller, so what this port can hold is the report the caller would
// send: a drift report that names the surface and carries the difference.
#[test]
fn a_drift_report_carries_what_a_notifier_would_send() {
    let render = common::resolver_render();
    let drifted = render.text.replace("IN A 192.0.2.6", "IN A 192.0.2.60");
    let report = dns_drift(&drifted, &render.text);
    assert_eq!(report.surfaces.len(), 1);
    assert_eq!(
        report.surfaces.first().map(|surface| surface.name.as_str()),
        Some("configuration")
    );
    assert!(report.text().starts_with("--- live"));
    assert!(report.to_string().contains("== drift: configuration"));
}

// ported: apply_dns.py tests/test_apply_dns.py::test_notify_reports_unconfigured_rather_than_pretending
//
// The reference refused to pretend a missing notification path was a success. The same rule here: a
// surface nobody could read is drift, never an empty diff.
#[test]
fn an_unreadable_surface_is_reported_rather_than_pretended() {
    let report = DriftReport::unreadable("configuration", "permission denied");
    assert!(report.is_drift());
    assert_eq!(report.text(), "unreadable: permission denied");
}

// The gate's own rules, pinned: records are a set and structure is a sequence.
#[test]
fn record_order_is_not_drift_and_access_control_order_is() {
    let render = common::resolver_render();
    let records_reordered = {
        let mut lines: Vec<String> = render.text.lines().map(str::to_owned).collect();
        let first = lines
            .iter()
            .position(|line| line.contains("local-data: \"code.overlay.example."));
        let second = lines
            .iter()
            .position(|line| line.contains("local-data: \"docs.overlay.example."));
        if let (Some(first), Some(second)) = (first, second) {
            lines.swap(first, second);
        }
        lines.join("\n")
    };
    assert!(!dns_drift(&records_reordered, &render.text).is_drift());

    let rules_reordered = render.text.replace(
        "  access-control: 192.0.2.0/24 allow\n  access-control: 198.51.100.0/24 allow",
        "  access-control: 198.51.100.0/24 allow\n  access-control: 192.0.2.0/24 allow",
    );
    assert_ne!(rules_reordered, render.text);
    assert!(dns_drift(&rules_reordered, &render.text).is_drift());
}

// The gotcha, not the reference: only whole-line comments are ignored, so a trailing comment on a
// directive is drift.
#[test]
fn a_trailing_comment_is_drift() {
    let render = common::resolver_render();
    let commented = render
        .text
        .replace("  port: 53", "  port: 53  # the resolver port");
    assert!(dns_drift(&commented, &render.text).is_drift());
    let commented_whole_line = render
        .text
        .replace("  port: 53", "# the resolver port\n  port: 53");
    assert!(!dns_drift(&commented_whole_line, &render.text).is_drift());
}

#[test]
fn the_interface_set_is_readable_from_the_text() {
    let render = common::resolver_render();
    assert_eq!(
        interfaces(&render.text),
        [
            "interface: 192.0.2.8".to_owned(),
            "interface: 198.51.100.157".to_owned()
        ]
    );
}
