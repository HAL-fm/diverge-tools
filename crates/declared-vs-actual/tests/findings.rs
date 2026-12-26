//! The diff: what a declaration claims, what a measurement supports, and which finding wins.
//!
//! The checks ported here are the reference's numbered checks 1, 2, 3, 4, 5, 8 and the decision
//! half of 10. The source script prints each check's banner, so the citation names the check number
//! and the banner text it printed.

use declared_vs_actual::{
    Declaration, Declarations, Kind, ListenerDeclaration, Observation, Severity, Threshold,
    Timestamp, UnitDeclaration, UnitMeasurement, Window, compare,
};

/// Five minutes after the observation below, so every collection in this file is fresh unless a test
/// says otherwise.
const NOW: Timestamp = Timestamp::from_secs(1_793_837_100);
const OBSERVED: &str = "2026-11-05T00:00:00Z";

fn declared() -> Declarations {
    Declarations::new(vec![
        Declaration::new(
            "h1",
            vec![
                UnitDeclaration::required("a.service").expect("a unit"),
                UnitDeclaration::optional("opt.service").expect("a unit"),
            ],
            vec![ListenerDeclaration::new(8080, Some("app")).expect("a listener")],
        )
        .expect("a declaration"),
    ])
    .expect("a declaration set")
}

/// A collection in which the named units are active, and every other declared unit is inactive.
fn measured(active: &[(&str, &str)], ports: &[u16]) -> Observation {
    let units = active
        .iter()
        .map(|(name, state)| {
            UnitMeasurement::new(name, Some(state), *state == "active").expect("a measurement")
        })
        .collect();
    Observation::new(
        "h1",
        Some(OBSERVED),
        Some("collector run"),
        units,
        ports.to_vec(),
    )
    .expect("an observation")
}

// ported: tests/test_inside_declared_vs_actual.py::check_1 ("1. A met declaration produces no findings")
#[test]
fn a_met_declaration_produces_no_findings() {
    let declared = declared();
    let observation = measured(
        &[("a.service", "active"), ("opt.service", "active")],
        &[8080],
    );
    let findings = compare(&declared, &observation, Window::from_secs(3_600), NOW)
        .expect("a declared subject");
    assert!(findings.is_empty());
    assert!(!findings.escalates(Threshold::Warning));
    assert_eq!(findings.to_string(), "no findings");
}

// ported: tests/test_inside_declared_vs_actual.py::check_2 ("2. An unmet required declaration is high, with runnable evidence")
#[test]
fn an_unmet_required_declaration_is_high_with_runnable_evidence() {
    let declared = declared();
    let observation = measured(
        &[("a.service", "inactive"), ("opt.service", "active")],
        &[8080],
    );
    let findings = compare(&declared, &observation, Window::from_secs(3_600), NOW)
        .expect("a declared subject");

    assert_eq!(findings.len(), 1);
    let finding = &findings.rows()[0];
    assert_eq!(finding.severity(), Severity::High);
    assert_eq!(finding.kind(), Kind::RequiredAbsent);
    // The evidence is the command a reader can run, not a sentence about it.
    assert_eq!(finding.evidence(), "systemctl is-active a.service");
    assert!(finding.subject().contains("a.service"));
    assert!(finding.subject().contains("inactive"));
    assert_eq!(finding.proposes(), "review");
    assert_eq!(finding.admitted_by(), "declaration");
    assert!(findings.escalates(Threshold::High));
}

// ported: tests/test_inside_declared_vs_actual.py::check_3 ("3. An unmet optional declaration is reported but not escalated")
#[test]
fn an_unmet_optional_declaration_is_reported_but_not_escalated() {
    let declared = declared();
    let observation = measured(
        &[("a.service", "active"), ("opt.service", "inactive")],
        &[8080],
    );
    let findings = compare(&declared, &observation, Window::from_secs(3_600), NOW)
        .expect("a declared subject");

    assert_eq!(findings.len(), 1);
    assert_eq!(findings.rows()[0].severity(), Severity::Info);
    assert_eq!(findings.rows()[0].kind(), Kind::OptionalAbsent);
    assert!(!findings.escalates(Threshold::High), "info is not a high");
    assert!(
        findings.escalates(Threshold::Warning),
        "reported, so it escalates at the warning threshold"
    );
}

// ported: tests/test_inside_declared_vs_actual.py::check_4 ("4. A missing listener is named with its port and process")
#[test]
fn a_missing_listener_is_named_with_its_port_and_process() {
    let declared = declared();
    let observation = measured(&[("a.service", "active"), ("opt.service", "active")], &[]);
    let findings = compare(&declared, &observation, Window::from_secs(3_600), NOW)
        .expect("a declared subject");

    assert_eq!(findings.len(), 1);
    let finding = &findings.rows()[0];
    assert_eq!(finding.kind(), Kind::ListenerAbsent);
    assert_eq!(finding.severity(), Severity::High);
    assert!(finding.subject().contains("8080"), "{}", finding.subject());
    assert!(finding.subject().contains("app"), "{}", finding.subject());
    assert!(finding.evidence().contains("ss -Hlnt"));
    assert!(finding.evidence().contains("8080"));
}

// ported: tests/test_inside_declared_vs_actual.py::check_5 ("5. An unmeasured unit is unmeasured, not absent")
#[test]
fn an_unmeasured_unit_is_unmeasured_not_absent() {
    let declared = declared();
    // a.service was never collected: this is a fault in the measurement, not a statement about the
    // subject, so it is a warning and the subject says which fault it is.
    let observation = measured(&[("opt.service", "active")], &[8080]);
    let findings = compare(&declared, &observation, Window::from_secs(3_600), NOW)
        .expect("a declared subject");

    assert_eq!(findings.len(), 1);
    let finding = &findings.rows()[0];
    assert_eq!(finding.severity(), Severity::Warning);
    assert!(finding.subject().starts_with("unmeasured"));
    assert_eq!(finding.kind(), Kind::Unmeasured);
    // The deliberate difference from the reference, which called this kind an absence: see the
    // crate docs, deviation 8. The fingerprint is unchanged either way.
    assert_ne!(finding.kind(), Kind::RequiredAbsent);
}

// ported: tests/test_inside_declared_vs_actual.py::check_8 ("8. A host with no declaration is refused, not called healthy")
#[test]
fn a_subject_with_no_declaration_is_refused_not_called_healthy() {
    let declared = declared();
    let stranger = Observation::new(
        "stranger",
        Some(OBSERVED),
        None,
        vec![UnitMeasurement::new("a.service", Some("active"), true).expect("a measurement")],
        vec![8080],
    )
    .expect("an observation");

    let refusal = compare(&declared, &stranger, Window::from_secs(3_600), NOW)
        .expect_err("a stranger is refused");
    assert_eq!(refusal.code(), "undeclared_subject");
    assert!(refusal.to_string().contains("no declaration"), "{refusal}");
}

// ported: tests/test_inside_declared_vs_actual.py::check_10 ("10. Exit codes keep 'could not measure' distinct from 'measured, unhealthy'")
//
// The exit codes themselves are the command line's, which this crate does not have; the decision
// they encoded is `escalates`, with the same three thresholds.
#[test]
fn the_escalation_decision_survives_without_an_exit_code() {
    let declared = declared();
    let high = compare(
        &declared,
        &measured(
            &[("a.service", "inactive"), ("opt.service", "active")],
            &[8080],
        ),
        Window::from_secs(3_600),
        NOW,
    )
    .expect("a declared subject");
    let info = compare(
        &declared,
        &measured(
            &[("a.service", "active"), ("opt.service", "inactive")],
            &[8080],
        ),
        Window::from_secs(3_600),
        NOW,
    )
    .expect("a declared subject");

    assert!(high.escalates(Threshold::High));
    assert!(high.escalates(Threshold::Warning));
    assert!(!high.escalates(Threshold::None), "report without failing");
    assert!(
        !info.escalates(Threshold::High),
        "info does not fail a high gate"
    );
    assert!(info.escalates(Threshold::Warning));
    assert!(!info.escalates(Threshold::None));
}

/// One subject, one finding: the precedence is a rule, not the order the checks ran in.
#[test]
fn one_subject_gets_one_finding_by_the_declared_precedence() {
    let declared = declared();
    // a.service is unmeasured *and* not active as far as anything knows; a listener is missing as
    // well. The unit gets exactly one finding, and it is the unmeasured one.
    let observation = measured(&[("opt.service", "active")], &[]);
    let findings = compare(&declared, &observation, Window::from_secs(3_600), NOW)
        .expect("a declared subject");

    let for_a: Vec<_> = findings
        .rows()
        .iter()
        .filter(|finding| finding.subject().contains("a.service"))
        .collect();
    assert_eq!(for_a.len(), 1, "{for_a:?}");
    assert_eq!(for_a[0].kind(), Kind::Unmeasured);
    // The listener is a different subject, so it is reported too.
    assert_eq!(findings.of_kind(Kind::ListenerAbsent).count(), 1);
    assert_eq!(findings.len(), 2);
}

/// Every declared unit gets a finding when none of them is met, and none is dropped.
#[test]
fn every_unmet_declaration_is_named() {
    let declared = declared();
    let observation = measured(&[("a.service", "inactive"), ("opt.service", "failed")], &[]);
    let findings = compare(&declared, &observation, Window::from_secs(3_600), NOW)
        .expect("a declared subject");
    assert_eq!(findings.len(), 3);
    assert_eq!(findings.severities(), vec![Severity::High, Severity::Info]);
}

/// The report does not depend on the order the declarations or the measurements arrived in.
#[test]
fn the_report_is_independent_of_input_order() {
    let forward = Declarations::new(vec![
        Declaration::new(
            "h1",
            vec![
                UnitDeclaration::required("a.service").expect("a unit"),
                UnitDeclaration::optional("opt.service").expect("a unit"),
            ],
            vec![
                ListenerDeclaration::new(8080, Some("app")).expect("a listener"),
                ListenerDeclaration::new(9090, Some("worker")).expect("a listener"),
            ],
        )
        .expect("a declaration"),
    ])
    .expect("a declaration set");

    let reversed = Declarations::new(vec![
        Declaration::new(
            "h1",
            vec![
                UnitDeclaration::optional("opt.service").expect("a unit"),
                UnitDeclaration::required("a.service").expect("a unit"),
            ],
            vec![
                ListenerDeclaration::new(9090, Some("worker")).expect("a listener"),
                ListenerDeclaration::new(8080, Some("app")).expect("a listener"),
            ],
        )
        .expect("a declaration"),
    ])
    .expect("a declaration set");

    let measured_forward = Observation::new(
        "h1",
        Some(OBSERVED),
        Some("collector run"),
        vec![
            UnitMeasurement::new("a.service", Some("inactive"), false).expect("a measurement"),
            UnitMeasurement::new("opt.service", Some("inactive"), false).expect("a measurement"),
        ],
        vec![8080],
    )
    .expect("an observation");
    let measured_reversed = Observation::new(
        "h1",
        Some(OBSERVED),
        Some("collector run"),
        vec![
            UnitMeasurement::new("opt.service", Some("inactive"), false).expect("a measurement"),
            UnitMeasurement::new("a.service", Some("inactive"), false).expect("a measurement"),
        ],
        vec![8080],
    )
    .expect("an observation");

    let left =
        compare(&forward, &measured_forward, Window::from_secs(3_600), NOW).expect("a check");
    let right =
        compare(&reversed, &measured_reversed, Window::from_secs(3_600), NOW).expect("a check");

    assert_eq!(left.rows(), right.rows(), "same findings, same order");
    assert_eq!(
        left.to_string(),
        right.to_string(),
        "same report, byte for byte"
    );
    assert_eq!(left.len(), 3);
}

/// The rendering a reader sees is one line plus its evidence, and it is stable.
#[test]
fn a_finding_renders_as_one_line_and_its_evidence() {
    let declared = declared();
    let observation = measured(
        &[("a.service", "inactive"), ("opt.service", "active")],
        &[8080],
    );
    let findings = compare(&declared, &observation, Window::from_secs(3_600), NOW)
        .expect("a declared subject");

    assert_eq!(
        findings.rows()[0].to_string(),
        "[high] required-absent declared unit not active: a.service (inactive)\n    \
         evidence: systemctl is-active a.service"
    );
    assert_eq!(
        findings.to_string(),
        "1 finding(s)\n[high] required-absent declared unit not active: a.service (inactive)\n    \
         evidence: systemctl is-active a.service"
    );
}

/// Only the declaration is measured: a measurement of an undeclared unit takes no part.
#[test]
fn a_measured_unit_the_declaration_does_not_declare_takes_no_part() {
    let declared = declared();
    let observation = Observation::new(
        "h1",
        Some(OBSERVED),
        Some("collector run"),
        vec![
            UnitMeasurement::new("a.service", Some("active"), true).expect("a measurement"),
            UnitMeasurement::new("opt.service", Some("active"), true).expect("a measurement"),
            // Nothing declares this one, and its being down says nothing about the contract.
            UnitMeasurement::new("stray.service", Some("failed"), false).expect("a measurement"),
        ],
        vec![8080],
    )
    .expect("an observation");

    let findings = compare(&declared, &observation, Window::from_secs(3_600), NOW)
        .expect("a declared subject");
    assert!(findings.is_empty(), "{findings}");
    assert!(
        !findings
            .rows()
            .iter()
            .any(|finding| finding.subject().contains("stray.service"))
    );
}

/// A label is 16 hex digits of the fingerprint and a stable prefix, and the digest is reachable.
#[test]
fn a_label_is_a_short_handle_on_the_full_digest() {
    let declared = declared();
    let observation = measured(
        &[("a.service", "inactive"), ("opt.service", "active")],
        &[8080],
    );
    let findings = compare(&declared, &observation, Window::from_secs(3_600), NOW)
        .expect("a declared subject");
    let finding = &findings.rows()[0];

    let label = finding.story_label();
    assert_eq!(
        label,
        format!("finding:{}", finding.fingerprint().label_suffix())
    );
    assert_eq!(label.len(), "finding:".len() + 16);
    assert!(
        finding
            .fingerprint()
            .as_str()
            .starts_with(&label["finding:".len()..])
    );
    assert_eq!(
        finding.fingerprint().as_str(),
        "eacdfd832edb7052247a4ff7d658e5a042a0d40e8774f8310ce5470411289b61",
        "the reference's digest for this triple"
    );
}
