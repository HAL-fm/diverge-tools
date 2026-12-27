//! The integrity layer: a pinned digest that must not drift.

mod support;

use contract_validate::{
    Document, Layer, Pin, PinStatus, Pins, Report, Validator, Value, Vendored, sha256_hex,
};

/// The invented bytes a pin is taken over.
const VETTED: &[u8] = br#"{"title": "Invented", "version": "0.1.0"}"#;

/// The same document after an edit in place.
const EDITED: &[u8] = br#"{"title": "Edited", "version": "0.1.0"}"#;

fn pin_set(pins: Vec<Pin>) -> Pins {
    Pins::new(pins).expect("a pin set")
}

fn active() -> Pin {
    Pin::active("release-contract", &sha256_hex(VETTED)).expect("a pin")
}

/// A report holding the findings of a verification, so the order and the codes are read the same way
/// every other layer's are.
fn report(pins: &Pins, vendored: &[Vendored<'_>]) -> Report {
    Report::from_findings(pins.verify(vendored))
}

// ported: vendor.py::verify_integrity (every active pin matches its locked digest)
#[test]
fn a_matching_digest_is_clean() {
    let pins = pin_set(vec![active()]);
    let report = report(&pins, &[Vendored::new("release-contract", VETTED)]);
    assert!(report.is_clean(), "{:?}", report.findings());
    assert_eq!(report.refusal(), None);
}

// ported: vendor.py::verify_integrity (a hash mismatch)
#[test]
fn drifted_bytes_are_a_finding_naming_both_digests() {
    let pins = pin_set(vec![active()]);
    let report = report(&pins, &[Vendored::new("release-contract", EDITED)]);
    assert_eq!(report.codes(), ["digest_drift"]);
    let finding = report.refusal().expect("one finding");
    assert_eq!(finding.layer(), Layer::Integrity);
    assert_eq!(finding.artifact(), "release-contract");
    assert_eq!(finding.location(), "digest");
    let detail = finding.detail();
    assert!(detail.contains(&sha256_hex(VETTED)[..12]), "{detail}");
    assert!(detail.contains(&sha256_hex(EDITED)[..12]), "{detail}");
}

// ported: vendor.py::verify_integrity (a vendored file that is missing)
#[test]
fn a_pinned_artifact_that_was_not_supplied_is_absent() {
    let pins = pin_set(vec![active()]);
    let report = report(&pins, &[]);
    assert_eq!(report.codes(), ["pin_absent"]);
    assert_eq!(report.refusal().expect("one").location(), "artifact");
}

// ported: the reference's regression test that superseded lock entries do not break integrity
#[test]
fn a_superseded_pin_is_history_and_is_not_verified() {
    let pins = pin_set(vec![
        active(),
        Pin::superseded("release-contract-old", &sha256_hex(EDITED)).expect("a pin"),
    ]);
    assert_eq!(
        pins.pins()[1].status(),
        PinStatus::Superseded,
        "the status is carried, not inferred"
    );
    let report = report(
        &pins,
        &[
            Vendored::new("release-contract", VETTED),
            // The path a superseded pin named now holds its successor, so hashing it would fail by
            // construction. It is not hashed.
            Vendored::new("release-contract-old", EDITED),
        ],
    );
    assert!(report.is_clean(), "{:?}", report.findings());
}

#[test]
fn an_artifact_that_no_pin_names_is_not_a_finding() {
    let pins = pin_set(vec![active()]);
    let report = report(
        &pins,
        &[
            Vendored::new("release-contract", VETTED),
            Vendored::new("something-else", b"unpinned"),
        ],
    );
    assert!(report.is_clean());
}

#[test]
fn the_pin_holds_when_one_supplied_copy_matches() {
    let pins = pin_set(vec![active()]);
    let report = report(
        &pins,
        &[
            Vendored::new("release-contract", EDITED),
            Vendored::new("release-contract", VETTED),
        ],
    );
    assert!(report.is_clean());
}

#[test]
fn a_drift_names_the_least_digest_so_the_order_the_copies_came_in_cannot_decide() {
    let pins = pin_set(vec![active()]);
    let first = report(
        &pins,
        &[
            Vendored::new("release-contract", EDITED),
            Vendored::new("release-contract", b"{}"),
        ],
    );
    let second = report(
        &pins,
        &[
            Vendored::new("release-contract", b"{}"),
            Vendored::new("release-contract", EDITED),
        ],
    );
    assert_eq!(first, second);
    assert_eq!(first.codes(), ["digest_drift"]);
}

#[test]
fn verify_returns_findings_in_the_documented_order_regardless_of_pin_order() {
    let names = ["alpha-contract", "beta-contract"];
    let mut forwards = Vec::new();
    let mut backwards = Vec::new();
    for name in names {
        backwards.insert(0, Pin::active(name, &sha256_hex(VETTED)).expect("a pin"));
        forwards.push(Pin::active(name, &sha256_hex(VETTED)).expect("a pin"));
    }
    let one = pin_set(forwards);
    let other = pin_set(backwards);
    let findings = one.verify(&[]);
    let reversed = other.verify(&[]);
    assert_eq!(findings, reversed);
    assert_eq!(
        findings
            .iter()
            .map(contract_validate::Finding::artifact)
            .collect::<Vec<_>>(),
        ["alpha-contract", "beta-contract"]
    );
}

#[test]
fn a_pin_whose_digest_is_upper_case_hex_is_refused_at_load() {
    let refusal = Pin::active("release-contract", &sha256_hex(VETTED).to_uppercase())
        .expect_err("a digest this crate can compare is lowercase");
    assert_eq!(refusal.code(), "malformed_digest");
}

#[test]
fn the_digest_of_the_document_the_pin_covers_is_recomputable_by_the_caller() {
    let pins = pin_set(vec![active()]);
    assert_eq!(pins.pins()[0].digest(), sha256_hex(VETTED));
    assert_eq!(pins.pins()[0].digest().len(), 64);
}

#[test]
fn an_integrity_finding_joins_a_document_report_after_the_layers_that_read_the_document() {
    let validator = Validator::new(support::release_spec(), Vec::new(), None).expect("one rule");
    let document = Document::new(
        "release.json",
        Value::object([
            ("release_id", Value::text("chart")),
            ("version_number", Value::integer(7)),
        ]),
    )
    .expect("a document");
    let mut findings = validator.validate(&document).findings().to_vec();
    findings.extend(pin_set(vec![active()]).verify(&[]));
    let report = Report::from_findings(findings);
    assert_eq!(report.codes(), ["missing_field", "pin_absent"]);
    assert_eq!(
        report.refusal().map(contract_validate::Finding::layer),
        Some(Layer::Schema),
        "the schema finding is the refusal; the integrity finding does not outrank it"
    );
}
