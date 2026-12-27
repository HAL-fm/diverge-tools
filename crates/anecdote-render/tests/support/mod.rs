//! Fixtures shared by the crate's tests.
//!
//! The template table here is the neutral text the crate ships plus the two markers the reference's
//! own bridge vocabulary supplied: its classifier field, whose value ends `=bridge_error`, and the
//! name of the bridge service it runs. Both arrive as caller data, which is the point of the
//! neutral default -- they are absent from the crate.

#![allow(dead_code)]

use anecdote_render::{Anecdote, Event, FaultClass, RenderError, Request, Templates, synthesize};

/// The template table the vectors are pinned against.
pub fn templates() -> Templates {
    Templates::neutral()
        .with_marker(
            FaultClass::BridgeSyncFault,
            "bridge_classifier=bridge_error",
        )
        .with_marker(FaultClass::BridgeSyncFault, "chatbridge")
}

/// The event the reference's fixtures built: tenant `tenant-a`, container `checkout`, host
/// `node-01`, status 500, and a timestamp inside the accepted subset.
pub fn event(raw: &str) -> Event<'_> {
    Event::new(raw)
        .with_tenant("tenant-a")
        .with_container("checkout")
        .with_hostname("node-01")
        .with_timestamp("2026-10-31T01:00:00Z")
        .with_status(500)
}

/// Render an event with the vector table, and take the message as its own preview.
pub fn render(event: &Event<'_>, preview: &str) -> Anecdote {
    synthesize(&Request::new(event, &templates(), preview)).expect("the vector renders")
}

/// Render an event with an explicit fault class.
pub fn render_class(event: &Event<'_>, failure: &str) -> Anecdote {
    synthesize(&Request::new(event, &templates(), "").with_fault_class(failure))
        .expect("the vector renders")
}

/// The refusal an event answers with.
pub fn refuse(event: &Event<'_>) -> RenderError {
    synthesize(&Request::new(event, &templates(), "")).expect_err("the vector is refused")
}
