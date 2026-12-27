//! The aggregate: every state, the two ways in, and the order independence.
//!
//! Partial publication is the state this crate exists for, so it is tested from both directions -
//! some accepted and some refused, and some accepted and some abandoned - and against the shapes
//! that must not reach it. The last test permutes three rows through all six orders, which is the
//! proof that neither the status nor the rendered summary depends on how the rows arrived.

use fanout_ledger::{
    Counts, Ledger, Outcome, Refusal, Stage, SubmissionStatus, Target, TargetResult,
};

fn target(name: &str) -> Target {
    Target::parse(name).expect("a well-formed target")
}

fn accepted(name: &str) -> TargetResult {
    TargetResult::accepted(target(name), format!("https://{name}.example/1"), 1)
        .expect("a consistent row")
}

fn refused(name: &str) -> TargetResult {
    TargetResult::refused(target(name), Stage::Write, "the target refused it", 1)
        .expect("a consistent row")
}

fn abandoned(name: &str) -> TargetResult {
    TargetResult::abandoned(target(name), Stage::Write, "503", 3).expect("a consistent row")
}

fn skipped(name: &str) -> TargetResult {
    TargetResult::skipped(target(name), "no payload was supplied").expect("a consistent row")
}

fn unreported(name: &str) -> TargetResult {
    TargetResult::unreported(target(name))
}

fn ledger(names: &[&str], rows: Vec<TargetResult>) -> Ledger {
    let requested: Vec<Target> = names.iter().map(|name| target(name)).collect();
    Ledger::from_results(&requested, rows).expect("a ledger")
}

fn code<T>(result: Result<T, Refusal>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(refusal) => refusal.code(),
    }
}

/// Every state of the aggregate, and the shapes that reach it.
#[test]
fn every_aggregate_state_is_reachable() {
    let cases: Vec<(Vec<&str>, Vec<TargetResult>, SubmissionStatus)> = vec![
        (vec![], vec![], SubmissionStatus::Pending),
        (
            vec!["alpha"],
            vec![unreported("alpha")],
            SubmissionStatus::Pending,
        ),
        (
            vec!["alpha", "beta"],
            vec![unreported("alpha"), unreported("beta")],
            SubmissionStatus::Pending,
        ),
        (
            vec!["alpha"],
            vec![accepted("alpha")],
            SubmissionStatus::Posted,
        ),
        (
            vec!["alpha", "beta"],
            vec![accepted("alpha"), accepted("beta")],
            SubmissionStatus::Posted,
        ),
        (
            vec!["alpha", "beta"],
            vec![accepted("alpha"), refused("beta")],
            SubmissionStatus::Partial,
        ),
        (
            vec!["alpha", "beta"],
            vec![accepted("alpha"), abandoned("beta")],
            SubmissionStatus::Partial,
        ),
        (
            vec!["alpha", "beta"],
            vec![accepted("alpha"), unreported("beta")],
            SubmissionStatus::Partial,
        ),
        (
            vec!["alpha"],
            vec![refused("alpha")],
            SubmissionStatus::Failed,
        ),
        (
            vec!["alpha", "beta"],
            vec![refused("alpha"), abandoned("beta")],
            SubmissionStatus::Failed,
        ),
        (
            vec!["alpha", "beta"],
            vec![refused("alpha"), skipped("beta")],
            SubmissionStatus::Failed,
        ),
        (
            vec!["alpha"],
            vec![skipped("alpha")],
            SubmissionStatus::Failed,
        ),
        (
            vec!["alpha", "beta"],
            vec![refused("alpha"), unreported("beta")],
            SubmissionStatus::Pending,
        ),
    ];

    let mut seen: Vec<&'static str> = Vec::new();
    for (names, rows, expected) in cases {
        let ledger = ledger(&names, rows);
        assert_eq!(
            ledger.status(),
            expected,
            "{names:?} should aggregate to {}",
            expected.as_str()
        );
        if !seen.contains(&ledger.status().as_str()) {
            seen.push(ledger.status().as_str());
        }
    }
    seen.sort_unstable();
    assert_eq!(seen, ["failed", "partial", "pending", "posted"]);
}

/// An empty request is pending, not posted: there is no target that accepted, so "every target
/// accepted" would be vacuous truth, and this crate does not report vacuous truth as a publication.
#[test]
fn an_empty_request_is_not_a_success() {
    let empty = ledger(&[], vec![]);
    assert_eq!(empty.status(), SubmissionStatus::Pending);
    assert!(!empty.status().is_complete());
    assert_eq!(empty.counts(), Counts::default());
    assert!(empty.results().is_empty());
    assert!(empty.unreported().next().is_none());
    assert_eq!(
        empty.to_string(),
        "submission pending: 0 targets (0 accepted, 0 refused, 0 abandoned, 0 skipped, 0 unreported)"
    );
}

/// A target that produced no result is a row, not a gap, and it keeps the ledger from claiming a
/// publication.
#[test]
fn a_target_with_no_result_is_a_row_and_never_a_success() {
    let ledger = ledger(&["alpha", "beta"], vec![accepted("alpha")]);

    let missing = ledger.result_for(&target("beta")).expect("a row for beta");
    assert_eq!(missing.outcome(), &Outcome::Unreported);
    assert_eq!(missing.attempts(), 0);
    assert_eq!(missing.retries(), 0);
    assert_eq!(
        ledger.unreported().map(Target::as_str).collect::<Vec<_>>(),
        ["beta"]
    );
    assert_eq!(ledger.status(), SubmissionStatus::Partial);
    assert_eq!(ledger.counts().unreported(), 1);
    assert_eq!(ledger.counts().total(), 2);
}

/// The reference answers `pending` here and this port answers `partial`. Both answers are on one
/// line in `tests/vectors/fanout.json`; this is the port's half of it, and the reason is that a
/// target which accepted is published whatever happens to the rest, so `pending` would invite a
/// retry of a submission that has already landed somewhere.
#[test]
fn one_target_published_is_partial_even_when_the_rest_are_unreported() {
    let ledger = ledger(&["alpha", "beta"], vec![accepted("alpha")]);
    assert_eq!(ledger.status(), SubmissionStatus::Partial);
    assert_eq!(ledger.counts().accepted(), 1);
    assert_eq!(ledger.counts().unreported(), 1);
}

/// With nothing accepted, an unreported target means no evidence either way, which is pending and
/// not failed: unknown is not a failure any more than it is a success.
#[test]
fn nothing_accepted_with_a_target_unreported_is_pending() {
    let ledger = ledger(&["alpha", "beta"], vec![refused("alpha")]);
    assert_eq!(ledger.status(), SubmissionStatus::Pending);
}

/// Two rows for one target, and a row for a target nobody asked for, are questions the aggregate
/// could only answer by picking a winner.
#[test]
fn contradictory_rows_are_refused() {
    assert_eq!(
        code(Ledger::from_results(
            &[target("alpha")],
            vec![accepted("alpha"), refused("alpha")]
        )),
        "duplicate_result"
    );
    assert_eq!(
        code(Ledger::from_results(
            &[target("alpha")],
            vec![accepted("alpha"), accepted("beta")]
        )),
        "unexpected_result"
    );
    assert_eq!(
        code(Ledger::from_results(
            &[target("alpha"), target("alpha")],
            vec![accepted("alpha")]
        )),
        "duplicate_target"
    );
}

/// A row whose outcome and attempt count disagree does not exist: an acceptance needs an attempt
/// behind it, and a skip or an unreported row cannot claim one.
#[test]
fn a_row_cannot_disagree_with_its_own_attempts() {
    assert_eq!(
        code(TargetResult::accepted(
            target("alpha"),
            "https://alpha.example/1",
            0
        )),
        "inconsistent_attempts"
    );
    assert_eq!(
        code(TargetResult::refused(
            target("alpha"),
            Stage::Write,
            "no",
            0
        )),
        "inconsistent_attempts"
    );
    assert_eq!(
        code(TargetResult::accepted(target("alpha"), "  ", 1)),
        "empty_receipt"
    );
    assert_eq!(
        code(TargetResult::refused(target("alpha"), Stage::Write, " ", 1)),
        "empty_detail"
    );
    assert_eq!(
        code(TargetResult::skipped(target("alpha"), "")),
        "empty_detail"
    );
}

/// The status, the rows and the rendering are the same whichever order the rows arrive in.
#[test]
fn the_ledger_does_not_depend_on_the_order_results_arrive() {
    let names = ["alpha", "beta", "gamma"];
    let rows = [accepted("alpha"), refused("beta"), abandoned("gamma")];

    let mut orders: Vec<Vec<TargetResult>> = Vec::new();
    for a in 0..3 {
        for b in 0..3 {
            for c in 0..3 {
                if a != b && b != c && a != c {
                    orders.push(vec![rows[a].clone(), rows[b].clone(), rows[c].clone()]);
                }
            }
        }
    }
    assert_eq!(orders.len(), 6, "three rows have six orders");

    let first = ledger(&names, orders[0].clone());
    assert_eq!(first.status(), SubmissionStatus::Partial);
    let rendered = first.to_string();
    assert!(
        rendered.contains("alpha: accepted at https://alpha.example/1")
            && rendered.contains("beta: refused at write (permanent): the target refused it")
            && rendered.contains("gamma: abandoned at write"),
        "the summary names every row: {rendered}"
    );
    assert!(
        rendered.find("alpha:").expect("alpha") < rendered.find("beta:").expect("beta")
            && rendered.find("beta:").expect("beta") < rendered.find("gamma:").expect("gamma"),
        "the rows are sorted by target: {rendered}"
    );

    for order in &orders {
        let other = ledger(&names, order.clone());
        assert_eq!(other, first, "the same rows are the same ledger");
        assert_eq!(other.status(), first.status());
        assert_eq!(other.to_string(), rendered, "and the same bytes");
        assert_eq!(other.counts(), first.counts());
    }
}

/// The counts are the five kinds and they add up to the request.
#[test]
fn the_counts_account_for_every_requested_target() {
    let ledger = ledger(
        &["alpha", "beta", "gamma", "delta", "epsilon"],
        vec![
            accepted("alpha"),
            refused("beta"),
            abandoned("gamma"),
            skipped("delta"),
            unreported("epsilon"),
        ],
    );

    let counts = ledger.counts();
    assert_eq!(counts.accepted(), 1);
    assert_eq!(counts.refused(), 1);
    assert_eq!(counts.abandoned(), 1);
    assert_eq!(counts.skipped(), 1);
    assert_eq!(counts.unreported(), 1);
    assert_eq!(counts.total(), 5);
    assert_eq!(counts.total() as usize, ledger.results().len());
    assert_eq!(
        counts.to_string(),
        "1 accepted, 1 refused, 1 abandoned, 1 skipped, 1 unreported"
    );
    assert_eq!(ledger.status(), SubmissionStatus::Partial);
}

/// A caller asking about a target it never requested gets nothing back rather than an invented row.
#[test]
fn a_result_is_only_available_for_a_requested_target() {
    let ledger = ledger(&["alpha"], vec![accepted("alpha")]);
    assert!(ledger.result_for(&target("beta")).is_none());
    assert_eq!(ledger.requested(), [target("alpha")]);
    assert_eq!(ledger.results().len(), 1);
}

/// A caller may hand in an unreported row explicitly; it is the same fact as omitting one, and two
/// rows for one target are still refused.
#[test]
fn an_explicit_unreported_row_is_the_same_fact() {
    let explicit = ledger(&["alpha"], vec![unreported("alpha")]);
    let omitted = ledger(&["alpha"], vec![]);
    assert_eq!(explicit, omitted);
    assert_eq!(explicit.status(), SubmissionStatus::Pending);
    assert_eq!(
        code(Ledger::from_results(
            &[target("alpha")],
            vec![unreported("alpha"), accepted("alpha")]
        )),
        "duplicate_result"
    );
}
