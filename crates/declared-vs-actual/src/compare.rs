//! The diff: what was declared, what was measured, and what follows.
//!
//! # The selection rule
//!
//! A subject can be unmet in more than one way at once, and this crate emits **one finding per
//! subject**, selected by the table below rather than by whichever check ran first. The order is
//! fixed and total, so permuting the declaration list or the measurement list cannot change which
//! finding a subject gets:
//!
//! | the unit's evidence | kind | severity |
//! |---|---|---|
//! | not measured at all | [`Kind::Unmeasured`] | [`Severity::Warning`] |
//! | measured, not running, required | [`Kind::RequiredAbsent`] | [`Severity::High`] |
//! | measured, not running, optional | [`Kind::OptionalAbsent`] | [`Severity::Info`] |
//! | measured and running | - | - |
//!
//! A declared listener is one case: absent, [`Kind::ListenerAbsent`], [`Severity::High`]. A listener
//! and a unit are different subjects, so both can be reported for one declaration.
//!
//! On top of the per-subject findings there is one finding about the measurement itself, when it is
//! not evidence: [`Kind::NotFresh`], [`Severity::High`]. It is not per subject because freshness is
//! a property of the collection - if its timestamp is missing, unreadable or out of the window then
//! nothing it says is current, and the honest report is one finding naming the reason rather than
//! one per declaration pretending each was judged.
//!
//! # Why "unmeasured" is not "absent"
//!
//! A unit the collection never looked at is not a unit that is down. Calling it absent would turn a
//! broken collector into a host finding, and the two need different people: one owns the subject,
//! the other owns the collector. It is reported, as its own kind, at warning severity - reported
//! rather than escalated, and never silently passed over.
//!
//! # Stability of the strings
//!
//! The subject lines and evidence commands here are the ones the reference produces, character for
//! character, because they are the fingerprint's input: `systemctl is-active <unit>`,
//! `ss -Hlnt | grep ':<port> '  # then: systemctl status <process>`, `unmeasured unit: <unit>`,
//! `declared unit not active: <unit> (<state>)` and
//! `declared listener not present: tcp/<port> (<process or unnamed>)`. A test in `tests/vectors/`
//! holds the digests the reference produced for them.
//!
//! Nothing volatile enters either string. The unfresh finding's reason is a code (`older_than_window`
//! and friends), never the instant that failed, and its evidence is the collector command, never the
//! timestamp it carried: a subject that changed per run would make every run a new finding and the
//! ledger's recurrence count meaningless.
//!
//! # Only the declaration is measured
//!
//! A measurement may mention a unit the declaration does not declare. It takes no part: there is no
//! claim about it to meet or miss, so it is neither reported as a finding nor allowed to stand in
//! for a declared unit that was not measured. The declaration is the whole contract.
//!
//! # No clock, no defaults
//!
//! `now` and `window` are the caller's. A collection that carries no instant is **not** dated here
//! as "now" (the reference did exactly that, which is what made an undated measurement look fresh);
//! it is reported as `missing_timestamp`.

use crate::Refusal;
use crate::declaration::{Declaration, Declarations};
use crate::finding::{Finding, Findings, Kind, Severity};
use crate::freshness::Window;
use crate::observation::Observation;
use crate::timestamp::Timestamp;

/// Diff one collection against the declarations, judged at `now` with `window`.
///
/// # Errors
///
/// [`Refusal::UndeclaredSubject`] when the collection is about a subject nothing declared. A
/// collection with no declaration is not evidence of health and is not evidence of unhealth either:
/// there is no contract to measure it against, so the check is refused rather than reported as a
/// clean subject or an unmet one.
pub fn compare(
    declarations: &Declarations,
    observation: &Observation,
    window: Window,
    now: Timestamp,
) -> Result<Findings, Refusal> {
    let subject = observation.subject();
    let declared: &Declaration =
        declarations
            .get(subject.as_str())
            .ok_or_else(|| Refusal::UndeclaredSubject {
                subject: subject.as_str().to_owned(),
            })?;

    let source = format!("host:{subject}");
    let observed = observation.observed().map(str::to_owned);
    let mut findings = Vec::new();

    for unit in declared.units() {
        let name = unit.name();
        match observation.unit(name) {
            // Unmeasured: the collector did not cover the declaration. Reported as its own kind,
            // never as an absence, because the fault is in the measurement.
            None => findings.push(Finding::new(
                source.clone(),
                format!("unmeasured unit: {name}"),
                format!("systemctl is-active {name}"),
                Severity::Warning,
                Kind::Unmeasured,
                observed.clone(),
            )),
            Some(measured) if !measured.is_active() => {
                let (severity, kind) = if unit.is_required() {
                    (Severity::High, Kind::RequiredAbsent)
                } else {
                    (Severity::Info, Kind::OptionalAbsent)
                };
                findings.push(Finding::new(
                    source.clone(),
                    format!(
                        "declared unit not active: {name} ({})",
                        measured.state_or_unknown()
                    ),
                    measured.command(),
                    severity,
                    kind,
                    observed.clone(),
                ));
            }
            Some(_) => {}
        }
    }

    for listener in declared.listeners() {
        let port = listener.port();
        if observation.listens(port) {
            continue;
        }
        let command = format!(
            "ss -Hlnt | grep ':{} '  # then: systemctl status {}",
            port.as_u16(),
            listener.process().unwrap_or("")
        );
        findings.push(Finding::new(
            source.clone(),
            format!(
                "declared listener not present: {} ({})",
                port.socket(),
                listener.process_or_unnamed()
            ),
            command.trim_end().to_owned(),
            Severity::High,
            Kind::ListenerAbsent,
            observed.clone(),
        ));
    }

    // The measurement itself, judged against the window ending at the instant the caller supplied.
    // An unfresh collection yields one finding, not one per declaration: it is the collection that
    // is not evidence.
    if let Some(reason) = window.judge(now, observation.evidence()).not_evidence() {
        findings.push(Finding::new(
            source,
            format!("measurement not fresh: {}", reason.code()),
            observation.collection_command(),
            Severity::High,
            Kind::NotFresh,
            observed,
        ));
    }

    Ok(Findings::assemble(findings))
}
