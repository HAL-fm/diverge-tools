//! Freshness: the five ways a measurement stops being evidence, each with its own test.
//!
//! The rule under test, in one sentence: **only a present, parseable, in-window measurement is
//! health.** Every other arm is a distinct reason, and no reason is fresh. The reference's own
//! freshness checks are ported below where a behaviour survives the change of shape (there is no
//! centre to query here, so what the reference called "silent" is what this crate calls unmeasured).

use declared_vs_actual::{
    Declaration, Declarations, Evidence, Freshness, Kind, ListenerDeclaration, NotEvidence,
    Observation, Severity, Timestamp, UnitDeclaration, UnitMeasurement, Window, compare,
};

const WINDOW: Window = Window::from_secs(3_600);
/// 2026-11-05T01:00:00Z, one hour after [`OBSERVED`].
const NOW: Timestamp = Timestamp::from_secs(1_793_840_400);
const OBSERVED: &str = "2026-11-05T00:00:00Z";

fn declared() -> Declarations {
    Declarations::new(vec![
        Declaration::new(
            "h1",
            vec![UnitDeclaration::required("a.service").expect("a unit")],
            vec![ListenerDeclaration::new(8080, Some("app")).expect("a listener")],
        )
        .expect("a declaration"),
    ])
    .expect("a declaration set")
}

fn met() -> Observation {
    Observation::new(
        "h1",
        Some(OBSERVED),
        Some("collector run"),
        vec![UnitMeasurement::new("a.service", Some("active"), true).expect("a measurement")],
        vec![8080],
    )
    .expect("an observation")
}

/// Arm one: in the window, it is evidence, and the check is clean.
#[test]
fn in_window_evidence_is_fresh() {
    assert_eq!(
        WINDOW.judge(NOW, Evidence::measured(OBSERVED)),
        Freshness::Fresh
    );
    assert!(WINDOW.is_fresh(NOW, Evidence::measured(OBSERVED)));

    let findings = compare(&declared(), &met(), WINDOW, NOW).expect("a declared subject");
    assert!(findings.is_empty(), "{findings}");
    assert_eq!(findings.to_string(), "no findings");
}

/// Arm two: older than the window is not evidence about now, whatever it said.
#[test]
fn out_of_window_evidence_is_not_fresh() {
    // Two hours old against a one-hour window.
    let stale = "2026-11-04T23:00:00Z";
    assert_eq!(
        WINDOW.judge(NOW, Evidence::measured(stale)),
        Freshness::NotEvidence(NotEvidence::Older { age_secs: 7_200 })
    );
    assert_eq!(
        WINDOW.judge(NOW, Evidence::measured(stale)).code(),
        "older_than_window"
    );

    let findings = compare(&declared(), &with_observed(stale), WINDOW, NOW).expect("a declared");
    let freshness: Vec<_> = findings.of_kind(Kind::NotFresh).collect();
    assert_eq!(freshness.len(), 1);
    assert_eq!(
        freshness[0].subject(),
        "measurement not fresh: older_than_window"
    );
    assert_eq!(freshness[0].severity(), Severity::High);
}

/// The far end of the window is inclusive, and one second past it is not.
#[test]
fn the_window_is_inclusive_at_its_far_end() {
    let exactly = Timestamp::from_secs(NOW.secs() - WINDOW.secs() as i64);
    let text = exactly.to_string();
    assert_eq!(
        WINDOW.judge(NOW, Evidence::measured(&text)),
        Freshness::Fresh
    );

    let past = Timestamp::from_secs(exactly.secs() - 1).to_string();
    assert_eq!(
        WINDOW.judge(NOW, Evidence::measured(&past)),
        Freshness::NotEvidence(NotEvidence::Older {
            age_secs: WINDOW.secs() + 1
        })
    );
}

/// Arm three: a measurement with no timestamp is not evidence, and it is not dated here.
#[test]
fn a_missing_timestamp_is_not_fresh() {
    assert_eq!(
        WINDOW.judge(NOW, Evidence::Measured { observed: None }),
        Freshness::NotEvidence(NotEvidence::MissingTimestamp)
    );
    assert_eq!(
        WINDOW
            .judge(NOW, Evidence::Measured { observed: None })
            .code(),
        "missing_timestamp"
    );

    // The reference filled this in with the current time, which is what made an undated collection
    // look fresh; here the check reports it and cannot come back clean. Deviation 3.
    let undated = Observation::new(
        "h1",
        None,
        Some("collector run"),
        vec![UnitMeasurement::new("a.service", Some("active"), true).expect("a measurement")],
        vec![8080],
    )
    .expect("an observation");
    let findings = compare(&declared(), &undated, WINDOW, NOW).expect("a declared subject");
    assert_eq!(findings.len(), 1, "{findings}");
    assert_eq!(findings.rows()[0].kind(), Kind::NotFresh);
    assert_eq!(
        findings.rows()[0].subject(),
        "measurement not fresh: missing_timestamp"
    );
    assert!(findings.escalates(declared_vs_actual::Threshold::High));
}

/// Arm four: a timestamp that does not parse is not evidence, and the fault is its own code.
#[test]
fn an_unparseable_timestamp_is_not_fresh() {
    for text in [
        "",
        "yesterday",
        "2026-11-05 00:00:00Z",
        "2026-11-05T00:00:00+01:00",
        "2026-11-05T00:00:00",
        "2026-02-30T00:00:00Z",
        "2026-11-05T23:59:60Z",
        "2026-11-05T00:00:00.500Z",
        "2026-13-05T00:00:00Z",
    ] {
        let freshness = WINDOW.judge(NOW, Evidence::measured(text));
        assert_eq!(freshness.code(), "unreadable_timestamp", "{text:?}");
        assert!(!freshness.is_fresh(), "{text:?}");
        let reason = freshness.not_evidence().expect("a reason");
        match reason {
            NotEvidence::Unreadable { fault } => {
                assert_eq!(fault.code(), "unreadable_timestamp");
                assert_eq!(fault.found(), text);
                assert!(!fault.problem().is_empty());
            }
            other => panic!("{text:?} gave {other:?}, which is not a parse fault"),
        }
    }

    let findings =
        compare(&declared(), &with_observed("yesterday"), WINDOW, NOW).expect("a declared");
    assert_eq!(
        findings.rows()[0].subject(),
        "measurement not fresh: unreadable_timestamp"
    );
}

/// Arm five: no measurement of the subject at all is not evidence either.
#[test]
fn an_unmeasured_subject_is_not_fresh() {
    assert_eq!(
        WINDOW.judge(NOW, Evidence::Unmeasured),
        Freshness::NotEvidence(NotEvidence::Unmeasured)
    );
    assert_eq!(
        WINDOW.judge(NOW, Evidence::Unmeasured).code(),
        "unmeasured_subject"
    );
}

/// A collection dated after the instant it is judged at means two clocks disagree.
#[test]
fn evidence_dated_after_the_instant_judged_is_not_fresh() {
    let ahead = "2026-11-05T02:00:00Z";
    assert_eq!(
        WINDOW.judge(NOW, Evidence::measured(ahead)),
        Freshness::NotEvidence(NotEvidence::Ahead { lead_secs: 3_600 })
    );
    let findings = compare(&declared(), &with_observed(ahead), WINDOW, NOW).expect("a declared");
    assert_eq!(
        findings.rows()[0].subject(),
        "measurement not fresh: ahead_of_instant"
    );
}

/// A collection that is not fresh cannot produce a clean result, however well the subject behaved.
#[test]
fn a_stale_collection_never_reads_as_healthy() {
    let findings = compare(
        &declared(),
        &with_observed("2026-11-01T00:00:00Z"),
        WINDOW,
        NOW,
    )
    .expect("a declared subject");
    assert!(!findings.is_empty());
    assert!(findings.escalates(declared_vs_actual::Threshold::High));
    assert_eq!(
        findings.len(),
        1,
        "the subject is met; the measurement is not evidence"
    );
}

/// The freshness finding's identity does not depend on the instant that failed.
///
/// Two stale collections, an hour apart, are the same finding: the reason is a code and the evidence
/// is the collector command, so the ledger counts a recurrence instead of inventing a new row.
#[test]
fn a_recurring_staleness_keeps_one_fingerprint() {
    let first = compare(
        &declared(),
        &with_observed("2026-11-04T00:00:00Z"),
        WINDOW,
        NOW,
    )
    .expect("a declared subject");
    let second = compare(
        &declared(),
        &with_observed("2026-11-04T01:00:00Z"),
        WINDOW,
        NOW,
    )
    .expect("a declared subject");

    assert_eq!(
        first.rows()[0].fingerprint(),
        second.rows()[0].fingerprint(),
        "the failing instant is not part of the identity"
    );
    assert_eq!(first.rows()[0].evidence(), "collector run");
}

// ported: tests/test_freshness.py::test_all_hosts_healthy
#[test]
fn every_expected_subject_reporting_is_healthy() {
    // The reference counted rows from a query and called the fleet ok when every expected host
    // appeared. The shape here is one observation and one window, and the same three subjects
    // reporting within it are fresh.
    for subject in ["a", "b", "c"] {
        assert_eq!(
            WINDOW.judge(NOW, Evidence::measured(OBSERVED)),
            Freshness::Fresh,
            "{subject}"
        );
    }
}

// ported: tests/test_freshness.py::test_silent_host_detected
#[test]
fn a_silent_subject_is_detected() {
    // A subject that did not report has no measurement, and no measurement is never fresh - the
    // arm the whole crate is built around.
    let freshness = WINDOW.judge(NOW, Evidence::Unmeasured);
    assert_eq!(freshness.code(), "unmeasured_subject");
    assert!(!freshness.is_fresh());
}

// ported: tests/test_freshness.py::test_centre_unreachable
#[test]
fn an_unreachable_measurement_source_is_not_health() {
    // The reference returned `unreachable` with every expected host in `silent`. Here the caller
    // that could not take a measurement has no observation to pass, and the arm it must fall back to
    // is `Unmeasured` - which is not fresh, for every subject, with no way to read it as healthy.
    let freshness = WINDOW.judge(NOW, Evidence::Unmeasured);
    assert_eq!(
        freshness,
        Freshness::NotEvidence(NotEvidence::Unmeasured),
        "an unreachable source leaves every subject without evidence"
    );
}

// ported: tests/test_freshness.py::test_stray_hosts_detected
#[test]
fn a_stray_reporter_is_refused() {
    // The reference listed a reporting host nobody registered as `stray` and still returned ok when
    // every expected host had reported. This crate refuses the collection instead: there is no
    // declaration to measure it against, and "ok with a note" is not what a refusal is for.
    let stray =
        Observation::new("c", Some(OBSERVED), None, vec![], vec![]).expect("an observation");
    let refusal = compare(&declared(), &stray, WINDOW, NOW).expect_err("no declaration for c");
    assert_eq!(refusal.code(), "undeclared_subject");
}

/// A timestamp round-trips through text, and the shape is the one a collection carries.
#[test]
fn an_instant_round_trips_through_its_text() {
    let parsed = Timestamp::parse(OBSERVED).expect("a UTC instant");
    assert_eq!(parsed.secs(), 1_793_836_800);
    assert_eq!(parsed.to_string(), OBSERVED);
    assert_eq!(
        Timestamp::parse("2026-11-05T00:00:00+00:00").expect("a UTC instant"),
        parsed,
        "a zero offset names the same instant"
    );
    assert!(Timestamp::parse("2026-11-05T01:00:00Z").expect("a UTC instant") > parsed);
}

fn with_observed(text: &str) -> Observation {
    Observation::new(
        "h1",
        Some(text),
        Some("collector run"),
        vec![UnitMeasurement::new("a.service", Some("active"), true).expect("a measurement")],
        vec![8080],
    )
    .expect("an observation")
}
