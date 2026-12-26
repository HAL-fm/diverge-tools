//! The fleet report: over the declared bridges, judged at an instant the caller supplies.
//!
//! The fail-closed claim under test is narrow and total: the fleet is healthy only when every declared
//! bridge has a fresh healthy measurement. Degraded, offline, stale, unmeasured and undeclared all
//! come back naming themselves.

use bridge_health::{
    BridgeId, Declaration, Endpoint, FleetVerdict, Instant, Latency, Level, Measurement, Origin,
    ProbeTable, Refusal, Status, Thresholds, Window,
};

const NOW: Instant = Instant::from_secs(1_700_000_000);

fn bridge(name: &str) -> BridgeId {
    BridgeId::parse(name).expect("a bridge identifier")
}

fn declare(name: &str, degrade_ms: u64, offline_ms: u64, window_secs: u64) -> Declaration {
    Declaration::new(
        bridge(name),
        Endpoint::parse(&format!("tcp://bridge.internal:7001/{name}")).expect("an endpoint"),
        Thresholds::new(
            Latency::from_millis(degrade_ms),
            Latency::from_millis(offline_ms),
        )
        .expect("ordered thresholds"),
        Window::from_secs(window_secs),
    )
}

fn table(declarations: Vec<Declaration>) -> ProbeTable {
    ProbeTable::new(declarations).expect("a table with no duplicates")
}

fn measured(name: &str, status: u16, micros: u64, at: Instant) -> Measurement {
    Measurement::probe(
        bridge(name),
        Status::new(status).expect("a status code"),
        Latency::from_micros(micros),
        at,
    )
}

fn code(report: &bridge_health::FleetReport, name: &str) -> &'static str {
    report
        .entry(&bridge(name))
        .expect("a declared bridge has an entry")
        .code()
}

#[test]
fn a_fleet_whose_bridges_are_all_freshly_healthy_is_healthy() {
    let declared = table(vec![
        declare("payments-a", 20, 200, 30),
        declare("payments-b", 20, 200, 30),
    ]);
    let report = declared.report(
        &[
            measured("payments-a", 200, 4_000, NOW.plus_secs(-2)),
            measured("payments-b", 201, 5_000, NOW),
        ],
        NOW,
    );

    assert_eq!(report.verdict(), FleetVerdict::Healthy);
    assert!(report.is_healthy());
    assert_eq!(report.declared(), 2);
    assert_eq!(report.not_healthy().len(), 0);
    assert!(report.undeclared().is_empty());
    assert_eq!(report.judged_at(), NOW);
    assert_eq!(
        report.to_string(),
        "2 bridges, judged at 1700000000.000000000s after the epoch: healthy"
    );
}

#[test]
fn one_degraded_bridge_makes_the_fleet_not_healthy_and_is_named() {
    let declared = table(vec![
        declare("payments-a", 20, 200, 30),
        declare("payments-b", 20, 200, 30),
    ]);
    let report = declared.report(
        &[
            measured("payments-a", 200, 4_000, NOW),
            measured("payments-b", 200, 40_000, NOW),
        ],
        NOW,
    );

    assert_eq!(report.verdict(), FleetVerdict::NotHealthy);
    assert_eq!(code(&report, "payments-a"), "healthy");
    assert_eq!(code(&report, "payments-b"), "degraded");
    assert_eq!(report.not_healthy().len(), 1);
    assert_eq!(report.not_healthy()[0].bridge().as_str(), "payments-b");
    assert_eq!(report.not_healthy()[0].level(), Some(Level::Degraded));
    assert!(report.to_string().contains("payments-b degraded"));
}

#[test]
fn one_offline_bridge_makes_the_fleet_not_healthy_and_is_named() {
    let declared = table(vec![
        declare("payments-a", 20, 200, 30),
        declare("payments-b", 20, 200, 30),
    ]);
    let report = declared.report(
        &[
            measured("payments-a", 200, 4_000, NOW),
            measured("payments-b", 503, 900, NOW),
        ],
        NOW,
    );

    assert_eq!(report.verdict(), FleetVerdict::NotHealthy);
    assert_eq!(code(&report, "payments-b"), "offline");
    // The verdict carries the measurement it came from, so the reason is checkable.
    let entry = report.entry(&bridge("payments-b")).expect("an entry");
    assert_eq!(
        entry.measurement().expect("a measurement").status().code(),
        503
    );
    assert_eq!(entry.level(), Some(Level::Offline));
}

#[test]
fn one_stale_bridge_makes_the_fleet_not_healthy_and_is_named() {
    let declared = table(vec![
        declare("payments-a", 20, 200, 30),
        declare("payments-b", 20, 200, 30),
    ]);
    let report = declared.report(
        &[
            measured("payments-a", 200, 4_000, NOW),
            // Healthy when it was taken, and 31 seconds old against a 30 second window.
            measured("payments-b", 200, 4_000, NOW.plus_secs(-31)),
        ],
        NOW,
    );

    assert_eq!(report.verdict(), FleetVerdict::NotHealthy);
    assert_eq!(code(&report, "payments-b"), "stale");
    let entry = report.entry(&bridge("payments-b")).expect("an entry");
    assert_eq!(
        entry.level(),
        None,
        "a stale measurement has no current level"
    );
    assert_eq!(
        entry.staleness().expect("a reason").code(),
        "older_than_window"
    );
    assert_eq!(
        entry.measurement().expect("carried").latency().micros(),
        4_000
    );
    assert!(report.to_string().contains("payments-b stale"));
}

#[test]
fn a_measurement_dated_after_the_instant_supplied_is_not_fresh() {
    // The crate does not assume the skew is small: whoever wrote the instant and whoever is judging
    // it disagree about the time, and until they agree the measurement corroborates nothing.
    let declared = table(vec![declare("payments-a", 20, 200, 30)]);
    let report = declared.report(&[measured("payments-a", 200, 4_000, NOW.plus_secs(1))], NOW);

    assert_eq!(report.verdict(), FleetVerdict::NotHealthy);
    assert_eq!(code(&report, "payments-a"), "stale");
    assert_eq!(
        report.entries()[0].staleness().expect("a reason").code(),
        "ahead_of_instant"
    );
}

#[test]
fn one_unmeasured_bridge_makes_the_fleet_not_healthy_and_is_named() {
    let declared = table(vec![
        declare("payments-a", 20, 200, 30),
        declare("payments-b", 20, 200, 30),
    ]);
    let report = declared.report(&[measured("payments-a", 200, 4_000, NOW)], NOW);

    assert_eq!(report.verdict(), FleetVerdict::NotHealthy);
    assert_eq!(code(&report, "payments-b"), "unmeasured");
    let entry = report.entry(&bridge("payments-b")).expect("an entry");
    assert_eq!(entry.measurement(), None, "nothing was measured");
    assert_eq!(entry.level(), None);
    assert_eq!(entry.bridge().as_str(), "payments-b");
    assert!(!entry.is_healthy());
    // Never skipped: it is in the entries and in the list an operator alerts on.
    assert_eq!(report.entries().len(), 2);
    assert!(report.to_string().contains("payments-b unmeasured"));
}

#[test]
fn an_undeclared_bridge_is_reported_and_is_never_healthy() {
    let declared = table(vec![declare("payments-a", 20, 200, 30)]);
    let report = declared.report(
        &[
            measured("payments-a", 200, 4_000, NOW),
            measured("legacy-z", 200, 1_000, NOW),
        ],
        NOW,
    );

    // The unknown bridge is not a declared member: it has no endpoint, no thresholds and no window,
    // so nothing here can adjudicate it and nothing here will borrow another bridge's rule to try.
    assert_eq!(report.declared(), 1);
    assert!(report.entry(&bridge("legacy-z")).is_none());
    assert_eq!(report.undeclared().len(), 1);
    let unknown = &report.undeclared()[0];
    assert_eq!(unknown.bridge().as_str(), "legacy-z");
    assert_eq!(unknown.code(), "unknown_bridge");
    assert_eq!(unknown.measurement().status().code(), 200);
    assert!(unknown.to_string().contains("not declared"));
    assert!(
        unknown
            .to_string()
            .contains("nothing in this report says it is well"),
        "the unknown bridge is never described as well"
    );
    // The declared fleet's own claim is unaffected and still holds on its own terms.
    assert_eq!(report.verdict(), FleetVerdict::Healthy);
}

#[test]
fn an_undeclared_measurement_never_stands_in_for_an_unmeasured_bridge() {
    let declared = table(vec![
        declare("payments-a", 20, 200, 30),
        declare("payments-b", 20, 200, 30),
    ]);
    // A measurement for a name that is not declared does not fill the hole for a name that is.
    let report = declared.report(
        &[
            measured("payments-a", 200, 4_000, NOW),
            measured("payments-c", 200, 4_000, NOW),
        ],
        NOW,
    );

    assert_eq!(code(&report, "payments-b"), "unmeasured");
    assert_eq!(report.undeclared().len(), 1);
    assert_eq!(report.verdict(), FleetVerdict::NotHealthy);
}

#[test]
fn a_table_that_declares_nothing_is_never_healthy() {
    let declared = ProbeTable::empty();
    let report = declared.report(&[], NOW);

    assert!(report.is_empty());
    assert_eq!(report.declared(), 0);
    assert_eq!(report.verdict(), FleetVerdict::NotHealthy);
    assert!(report.entries().is_empty());
    // Vacuously "every bridge is healthy" is not a claim about a fleet.
    assert!(report.to_string().contains("declares no bridges"));
}

#[test]
fn entries_follow_declaration_order() {
    let declared = table(vec![
        declare("zeta-a", 20, 200, 30),
        declare("alpha-b", 20, 200, 30),
        declare("middle-c", 20, 200, 30),
    ]);
    let report = declared.report(&[], NOW);

    let order: Vec<&str> = report
        .entries()
        .iter()
        .map(|entry| entry.bridge().as_str())
        .collect();
    assert_eq!(order, vec!["zeta-a", "alpha-b", "middle-c"]);
}

#[test]
fn the_newest_measurement_of_a_bridge_wins() {
    let declared = table(vec![declare("payments-a", 20, 200, 30)]);
    let report = declared.report(
        &[
            measured("payments-a", 503, 900, NOW.plus_secs(-20)),
            measured("payments-a", 200, 40_000, NOW.plus_secs(-1)),
            measured("payments-a", 200, 4_000, NOW.plus_secs(-10)),
        ],
        NOW,
    );

    // The newest reading is the degraded one: the bridge is answering, slowly, now. An older reading
    // does not get a vote, in either direction.
    assert_eq!(code(&report, "payments-a"), "degraded");
    assert_eq!(
        report.entries()[0]
            .measurement()
            .expect("a measurement")
            .latency()
            .micros(),
        40_000
    );
}

#[test]
fn two_measurements_at_one_instant_resolve_to_the_worse_level() {
    let declared = table(vec![declare("payments-a", 20, 200, 30)]);
    let healthy = measured("payments-a", 200, 4_000, NOW);
    let offline = measured("payments-a", 503, 900, NOW);

    let in_order = declared.report(&[healthy.clone(), offline.clone()], NOW);
    let reversed = declared.report(&[offline, healthy], NOW);

    // A disagreement about one instant is not evidence of health, and the answer does not depend on
    // which one the caller listed first.
    assert_eq!(code(&in_order, "payments-a"), "offline");
    assert_eq!(code(&reversed, "payments-a"), "offline");
    assert_eq!(in_order.entries(), reversed.entries());
}

#[test]
fn the_report_does_not_depend_on_the_order_of_the_slice() {
    let declared = table(vec![
        declare("payments-a", 20, 200, 30),
        declare("payments-b", 20, 200, 30),
    ]);
    let first = measured("payments-a", 200, 4_000, NOW.plus_secs(-3));
    let second = measured("payments-a", 200, 10_000, NOW.plus_secs(-1));
    let third = measured("payments-b", 200, 5_000, NOW.plus_secs(-2));

    let one = declared.report(&[first.clone(), second.clone(), third.clone()], NOW);
    let two = declared.report(&[third.clone(), first.clone(), second.clone()], NOW);
    let three = declared.report(&[second, third, first], NOW);

    assert_eq!(one, two);
    assert_eq!(two, three);
    assert_eq!(one.verdict(), FleetVerdict::Healthy);
}

#[test]
fn freshness_is_judged_against_the_instant_supplied_and_not_a_clock() {
    let declared = table(vec![declare("payments-a", 20, 200, 30)]);
    let measurements = [measured("payments-a", 200, 4_000, NOW)];

    // One measurement, three instants. Nothing in the crate read a clock to decide any of them.
    assert_eq!(
        declared.report(&measurements, NOW).verdict(),
        FleetVerdict::Healthy
    );
    assert_eq!(
        declared.report(&measurements, NOW.plus_secs(30)).verdict(),
        FleetVerdict::Healthy,
        "a measurement exactly at the window is fresh"
    );
    assert_eq!(
        declared.report(&measurements, NOW.plus_secs(31)).verdict(),
        FleetVerdict::NotHealthy,
        "one second past the window is not"
    );
    assert_eq!(
        declared.report(&measurements, NOW.plus_secs(-1)).verdict(),
        FleetVerdict::NotHealthy,
        "judged before the measurement was taken, it is dated in the future"
    );
}

#[test]
fn a_zero_window_accepts_only_a_measurement_at_the_instant_supplied() {
    let declared = table(vec![declare("payments-a", 20, 200, 0)]);
    assert_eq!(
        declared
            .report(&[measured("payments-a", 200, 4_000, NOW)], NOW)
            .verdict(),
        FleetVerdict::Healthy
    );
    assert_eq!(
        declared
            .report(
                &[measured("payments-a", 200, 4_000, NOW.plus_secs(-1))],
                NOW
            )
            .verdict(),
        FleetVerdict::NotHealthy
    );
}

#[test]
fn each_bridge_is_judged_by_its_own_declared_thresholds_and_window() {
    let declared = table(vec![
        // A tolerant bridge: 40ms is still healthy for it.
        declare("payments-a", 40, 400, 30),
        // A strict one: the same 40ms is degraded.
        declare("payments-b", 20, 200, 5),
    ]);
    let report = declared.report(
        &[
            measured("payments-a", 200, 35_000, NOW.plus_secs(-20)),
            measured("payments-b", 200, 35_000, NOW.plus_secs(-6)),
        ],
        NOW,
    );

    assert_eq!(code(&report, "payments-a"), "healthy");
    assert_eq!(code(&report, "payments-b"), "stale", "its window is 5s");
    assert_eq!(report.verdict(), FleetVerdict::NotHealthy);
}

#[test]
fn every_way_a_fleet_stops_being_healthy_is_named_at_once() {
    let declared = table(vec![
        declare("payments-a", 20, 200, 30),
        declare("payments-b", 20, 200, 30),
        declare("payments-c", 20, 200, 30),
        declare("payments-d", 20, 200, 30),
    ]);
    let report = declared.report(
        &[
            measured("payments-a", 200, 4_000, NOW),
            measured("payments-b", 200, 40_000, NOW),
            measured("payments-c", 500, 900, NOW),
            measured("payments-d", 200, 4_000, NOW.plus_secs(-90)),
        ],
        NOW,
    );

    let named: Vec<(&str, &str)> = report
        .not_healthy()
        .iter()
        .map(|entry| (entry.bridge().as_str(), entry.code()))
        .collect();
    assert_eq!(
        named,
        vec![
            ("payments-b", "degraded"),
            ("payments-c", "offline"),
            ("payments-d", "stale")
        ]
    );
    assert_eq!(report.verdict(), FleetVerdict::NotHealthy);
}

#[test]
fn a_report_over_an_empty_slice_of_measurements_names_every_bridge_unmeasured() {
    let declared = table(vec![
        declare("payments-a", 20, 200, 30),
        declare("payments-b", 20, 200, 30),
    ]);
    let report = declared.report(&[], NOW);

    assert_eq!(report.not_healthy().len(), 2);
    assert!(
        report
            .entries()
            .iter()
            .all(|entry| entry.code() == "unmeasured")
    );
}

#[test]
fn a_declaration_is_kept_as_it_was_declared() {
    let declaration = declare("payments-a", 20, 200, 30);
    assert_eq!(declaration.bridge().as_str(), "payments-a");
    assert_eq!(
        declaration.endpoint().as_str(),
        "tcp://bridge.internal:7001/payments-a"
    );
    assert_eq!(
        declaration.thresholds().degrade_from(),
        Latency::from_millis(20)
    );
    assert_eq!(declaration.max_age(), Window::from_secs(30));

    let declared = table(vec![declaration.clone()]);
    assert!(declared.is_declared(&bridge("payments-a")));
    assert!(!declared.is_declared(&bridge("payments-b")));
    assert_eq!(declared.len(), 1);
    assert!(!declared.is_empty());
    assert_eq!(declared.iter().count(), 1);
    assert_eq!((&declared).into_iter().count(), 1);
    assert_eq!(
        declared.declaration(&bridge("payments-a")),
        Some(&declaration)
    );
    assert_eq!(declared.declaration(&bridge("payments-b")), None);
    assert_eq!(declared.to_string(), "a declared fleet of 1 bridges");
}

#[test]
fn a_second_declaration_for_one_bridge_is_refused_and_changes_nothing() {
    let declared = table(vec![declare("payments-a", 20, 200, 30)]);
    let mut declared = declared;
    let refusal = declared
        .declare(declare("payments-a", 40, 400, 5))
        .expect_err("the bridge is already declared");

    assert_eq!(refusal.code(), "duplicate_declaration");
    match refusal {
        Refusal::DuplicateDeclaration { bridge } => assert_eq!(bridge.as_str(), "payments-a"),
        other => panic!("expected a duplicate declaration, got {other}"),
    }
    // The first declaration still stands, so a caller that ignored the refusal has a coherent table.
    assert_eq!(declared.len(), 1);
    assert_eq!(
        declared
            .declaration(&bridge("payments-a"))
            .expect("the first declaration")
            .max_age(),
        Window::from_secs(30)
    );
}

#[test]
fn the_origin_of_a_measurement_is_carried_into_the_report() {
    let declared = table(vec![declare("payments-a", 20, 200, 30)]);
    let report = declared.report(&[measured("payments-a", 200, 4_000, NOW)], NOW);
    assert_eq!(
        report.entries()[0]
            .measurement()
            .expect("a measurement")
            .origin(),
        Origin::Probe
    );
}
