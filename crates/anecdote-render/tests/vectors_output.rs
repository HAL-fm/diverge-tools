//! The output vectors: the bulletins and their order, the bridge bulletin, the preview, the
//! executive sentence, the log link and the empty payload.

mod support;

use anecdote_render::{
    Anecdote, ClassTemplate, Event, FaultClass, Field, RenderError, Request, Selector, Severity,
    Verbosity, synthesize,
};
use support::{event, refuse, render, templates};

#[test]
fn one_anecdote_is_pinned_field_by_field() {
    let event = event("pq: too many connections");
    let anecdote = render(&event, "pq: too many connections");
    assert_eq!(
        anecdote,
        Anecdote {
            anecdote_id: "DB_CONNECTION_EXHAUSTION",
            selector: Selector::Pattern(anecdote_render::FaultClass::DbConnectionExhaustion),
            severity: Severity::High,
            headline: "[HIGH] Database Connection Congestion (Tenant: tenant-a)".to_owned(),
            narrative: "At 01:00:00 UTC, checkout faced temporary database connection pool \
                        starvation. Upstream queries queued momentarily before failing gracefully."
                .to_owned(),
            sanitized_preview: "pq: too many connections".to_owned(),
            customer_impact: "Transient latency spike or temporary 503 error on active user \
                              queries."
                .to_owned(),
            resolution_guidance: "Connection pools are automatically recycling. No data was \
                                  corrupted."
                .to_owned(),
            bulletins: vec![
                "Location: `checkout` on `node-01`".to_owned(),
                "Time: 01:00:00 UTC".to_owned(),
                "Severity: HIGH".to_owned(),
                "Customer Impact: Transient latency spike or temporary 503 error on active user \
                 queries."
                    .to_owned(),
                "Status: Connection pools are automatically recycling. No data was corrupted."
                    .to_owned(),
            ],
            log_url: "https://logs.invalid/container/checkout".to_owned(),
            action_required: false,
        }
    );
}

#[test]
fn the_bulletins_are_in_the_declared_order() {
    let anecdote = render(&event("bridge=relay"), "");
    let bulletins = &anecdote.bulletins;
    assert_eq!(
        bulletins.len(),
        6,
        "five fixed bulletins and the bridge: {bulletins:?}"
    );
    let heads: Vec<&str> = bulletins
        .iter()
        .filter_map(|line| line.split(':').next())
        .collect();
    assert_eq!(
        heads,
        [
            "Location",
            "Time",
            "Severity",
            "Customer Impact",
            "Status",
            "Bridge Protocol"
        ]
    );
    assert_eq!(
        bulletins.get(5).map(String::as_str),
        Some("Bridge Protocol: `relay`")
    );
}

#[test]
fn a_bridge_field_supplies_the_bulletin() {
    let event = event("bridge sync failed").with_bridge_protocol("relay");
    let anecdote = render(&event, "");
    assert_eq!(
        anecdote.bulletins.last().map(String::as_str),
        Some("Bridge Protocol: `relay`")
    );
}

#[test]
fn a_bridge_field_beats_the_message() {
    let event = event("bridge=relay").with_bridge_protocol("field-wins");
    let anecdote = render(&event, "");
    assert_eq!(
        anecdote.bulletins.last().map(String::as_str),
        Some("Bridge Protocol: `field-wins`")
    );
}

#[test]
fn a_bridge_field_of_none_suppresses_the_bulletin() {
    // Measured: `none` is the sentinel, and it suppresses the message's own marker too.
    let event = event("bridge=relay").with_bridge_protocol("none");
    let anecdote = render(&event, "");
    assert_eq!(anecdote.bulletins.len(), 5);
    assert!(
        !anecdote
            .bulletins
            .iter()
            .any(|line| line.starts_with("Bridge")),
        "no bridge bulletin: {:?}",
        anecdote.bulletins
    );
}

#[test]
fn the_message_supplies_the_bulletin_when_the_field_is_empty() {
    for field in [Field::Absent, Field::Text("")] {
        let event = event("bridge=relay").with_bridge_protocol(field);
        let anecdote = render(&event, "");
        assert_eq!(
            anecdote.bulletins.last().map(String::as_str),
            Some("Bridge Protocol: `relay`"),
            "field {field:?} falls back to the message"
        );
    }
}

#[test]
fn the_message_marker_takes_the_first_word_run() {
    let event = support::event("bridge=a-b");
    let anecdote = render(&event, "");
    assert_eq!(
        anecdote.bulletins.last().map(String::as_str),
        Some("Bridge Protocol: `a`")
    );
    // A run of word characters, and nothing else.
    let underscored = support::event("bridge=sync_fault_2 then");
    assert_eq!(
        render(&underscored, "")
            .bulletins
            .last()
            .map(String::as_str),
        Some("Bridge Protocol: `sync_fault_2`")
    );
}

#[test]
fn a_bridge_marker_with_no_word_after_it_supplies_nothing() {
    let anecdote = render(&event("bridge="), "");
    assert_eq!(anecdote.bulletins.len(), 5);
    // And the marker with no word run is not a bridge fault either, so the template is generic.
    assert_eq!(anecdote.anecdote_id, "GENERIC_APPLICATION_FAULT");
}

#[test]
fn the_message_marker_is_case_sensitive_for_the_bulletin_but_not_for_the_class() {
    // Measured on the reference: the class pattern was case-insensitive and the bulletin's own
    // search was not, so a capitalised marker selected the bridge template and named no protocol.
    let event = event("Bridge=relay");
    let anecdote = render(&event, "");
    assert_eq!(anecdote.anecdote_id, "BRIDGE_SYNC_FAULT");
    assert_eq!(anecdote.bulletins.len(), 5, "no bridge bulletin");
}

#[test]
fn a_bridge_field_that_is_not_text_is_refused() {
    // gotcha 8: the reference rendered `5` and `True` into the bulletin. A protocol name is text.
    for field in [Field::Integer(5), Field::Boolean(true)] {
        let event = event("bridge sync failed").with_bridge_protocol(field);
        assert_eq!(
            refuse(&event),
            RenderError::FieldNotText {
                field: "bridge_protocol"
            }
        );
    }
}

#[test]
fn the_preview_is_the_callers_string_capped_at_250_characters() {
    let long = "x".repeat(260);
    let anecdote = render(&event("pq: too many connections"), &long);
    assert_eq!(anecdote.sanitized_preview.chars().count(), 250);
    assert_eq!(anecdote.sanitized_preview.len(), 250);

    // Characters, not bytes: 251 accented characters keep 250 of them, which is 500 bytes.
    let accented = "\u{e9}".repeat(251);
    let anecdote = render(&event("pq: too many connections"), &accented);
    assert_eq!(anecdote.sanitized_preview.chars().count(), 250);
    assert_eq!(anecdote.sanitized_preview.len(), 500);
}

#[test]
fn the_preview_is_not_touched_by_this_crate() {
    // gotcha 5: the preview arrives already sanitized. These are the reference's own sanitizer
    // vectors, and the crate passes each of them through unchanged -- redaction happens once, in
    // the crate that owns it.
    for line in [
        "connect 10.0.0.5 failed",
        "password=hunter2",
        "open /var/log/app/file.log",
        "  spaced  ",
        "/a/b",
        "999.1.1.1",
        "key=",
        "",
    ] {
        let anecdote = render(&event("pq: too many connections"), line);
        assert_eq!(anecdote.sanitized_preview, line, "preview {line:?}");
    }
}

#[test]
fn the_executive_narrative_is_one_sentence() {
    let event = event("panic: nil dereference");
    let anecdote =
        synthesize(&Request::new(&event, &templates(), "").with_verbosity(Verbosity::Executive))
            .expect("the vector renders");
    assert_eq!(
        anecdote.narrative,
        "A brief unhandled application exception occurred on tenant tenant-a. Specific \
         transaction could not be completed. Error payload has been captured for engineers with \
         log-viewer drill-down."
    );
    // The headline still carries the severity and the tenant.
    assert_eq!(
        anecdote.headline,
        "[HIGH] Unhandled Application Exception (Tenant: tenant-a)"
    );
}

#[test]
fn the_executive_narrative_lower_cases_the_filled_headline() {
    // The generic headline names the container, and the sentence carries that filled headline.
    let event = event("disk quota exceeded");
    let anecdote =
        synthesize(&Request::new(&event, &templates(), "").with_verbosity(Verbosity::Executive))
            .expect("the vector renders");
    assert!(
        anecdote
            .narrative
            .starts_with("A brief application anomaly in checkout occurred on tenant tenant-a."),
        "narrative: {}",
        anecdote.narrative
    );
}

#[test]
fn debug_leaves_the_normal_narrative() {
    let event = event("panic: nil dereference");
    let debug =
        synthesize(&Request::new(&event, &templates(), "").with_verbosity(Verbosity::Debug))
            .expect("the vector renders");
    let plain = render(&event, "");
    assert_eq!(debug.narrative, plain.narrative);
    assert!(
        plain
            .narrative
            .starts_with("At 01:00:00 UTC, checkout encountered")
    );
}

#[test]
fn only_the_exact_verbosity_names_translate() {
    // The reference compared against the exact string `executive`: `Executive` and `EXECUTIVE` both
    // left the normal narrative alone. A name that is not one of the three translates to nothing,
    // so a caller cannot get the executive sentence from a near miss.
    assert_eq!(
        Verbosity::from_name("executive"),
        Some(Verbosity::Executive)
    );
    assert_eq!(
        Verbosity::from_name("user_friendly"),
        Some(Verbosity::UserFriendly)
    );
    assert_eq!(Verbosity::from_name("debug"), Some(Verbosity::Debug));
    for name in ["Executive", "EXECUTIVE", "exec", "", " verbose"] {
        assert_eq!(Verbosity::from_name(name), None, "name {name:?}");
    }
    assert_eq!(Verbosity::default(), Verbosity::UserFriendly);
}

#[test]
fn the_empty_payload_is_a_generic_anomaly_on_the_defaults() {
    let event = Event::new("");
    let anecdote = render(&event, "");
    assert_eq!(anecdote.anecdote_id, "GENERIC_APPLICATION_FAULT");
    assert_eq!(anecdote.selector, Selector::Generic);
    assert_eq!(
        anecdote.headline,
        "[HIGH] Application Anomaly in workload (Tenant: global)"
    );
    assert_eq!(
        anecdote.narrative,
        "At just now, workload returned status code 500 while processing a workload transaction."
    );
    assert_eq!(
        anecdote.bulletins.first().map(String::as_str),
        Some("Location: `workload` on `host`")
    );
    assert_eq!(anecdote.log_url, "https://logs.invalid/container/workload");
    assert!(!anecdote.action_required);
}

#[test]
fn a_container_named_like_a_placeholder_is_never_expanded() {
    // A template is filled in one pass, so a substituted value is not scanned again.
    for container in [
        "{time_str}",
        "{container}",
        "{status_code}",
        "{{container}}",
    ] {
        let event = event("panic: nil dereference").with_container(container);
        let anecdote = render(&event, "");
        assert!(
            anecdote
                .narrative
                .contains(&format!("At 01:00:00 UTC, {container} encountered")),
            "container {container:?} stays literal: {}",
            anecdote.narrative
        );
        assert_eq!(
            anecdote.headline,
            "[HIGH] Unhandled Application Exception (Tenant: tenant-a)"
        );
    }
}

#[test]
fn a_placeholder_in_the_generic_narrative_is_never_expanded() {
    // The reference built this template with an f-string and then formatted it again, so a
    // placeholder in the container expanded here and nowhere else. One pass, everywhere.
    let event = event("disk quota exceeded").with_container("{status_code}");
    let anecdote = render(&event, "");
    assert_eq!(
        anecdote.narrative,
        "At 01:00:00 UTC, {status_code} returned status code 500 while processing a workload \
         transaction."
    );
}

#[test]
fn the_log_link_is_the_callers_template() {
    let table =
        templates().with_log_url("https://records.example.test/tenant/tenant-a?c={container}");
    let event = event("pq: too many connections");
    let anecdote = synthesize(&Request::new(&event, &table, "")).expect("the vector renders");
    assert_eq!(
        anecdote.log_url,
        "https://records.example.test/tenant/tenant-a?c=checkout"
    );
}

#[test]
fn an_unknown_placeholder_is_refused() {
    let table = templates().with_log_url("https://records.example.test/{incident}");
    let event = event("pq: too many connections");
    let refused =
        synthesize(&Request::new(&event, &table, "")).expect_err("the template is refused");
    assert_eq!(
        refused,
        RenderError::UnknownPlaceholder {
            name: "incident".to_owned()
        }
    );
    assert_eq!(refused.code(), "unknown_placeholder");
}

#[test]
fn an_unclosed_placeholder_is_refused() {
    let table = templates().with_log_url("https://records.example.test/{container");
    let event = event("pq: too many connections");
    let refused =
        synthesize(&Request::new(&event, &table, "")).expect_err("the template is refused");
    assert_eq!(refused, RenderError::UnclosedPlaceholder);
    assert_eq!(refused.code(), "unclosed_placeholder");
}

#[test]
fn a_callers_template_replaces_the_text_and_keeps_the_identifier() {
    let table = templates().with_template(
        FaultClass::DbConnectionExhaustion,
        recent_database_template(),
    );
    let event = event("pq: too many connections");
    let anecdote = synthesize(&Request::new(&event, &table, "")).expect("the vector renders");
    assert_eq!(anecdote.anecdote_id, "DB_CONNECTION_EXHAUSTION");
    assert_eq!(
        anecdote.headline,
        "[MEDIUM] Local Wording (Tenant: tenant-a)"
    );
    assert_eq!(
        anecdote.narrative,
        "checkout stalled for tenant-a at 01:00:00 UTC."
    );
}

fn recent_database_template() -> ClassTemplate {
    ClassTemplate {
        headline: "Local Wording".to_owned(),
        narrative: "{container} stalled for tenant-a at {time_str}.".to_owned(),
        impact: "None.".to_owned(),
        guidance: "Nothing.".to_owned(),
        severity: Severity::Medium,
        action_required: true,
    }
}
