//! Announcements: the declared set, and what a run actually collected.
//!
//! Two lists, and the difference between them is the point. [`Manifest::announcements`] is the
//! declaration - everything the manifest says should be announced, ordered by procedure name and
//! then by the order each procedure declared them in. [`ProvisionReport::announcements`] is the
//! subset a run earned: an event is collected only from a transition that reached its declared
//! success, because a report that listed an event for a system that did not converge would be
//! naming an announcement nobody emitted.

mod support;

use converge_kernel::{Announcement, Manifest, Operation, run_provision};
use support::{Provisioner, announcement, build, desired, ids, permutations, procedure, shipped};

fn declared_manifest() -> Manifest {
    build(
        &[
            ("alpha", desired("alpha", &[], "alpha.provision")),
            ("beta", desired("beta", &[], "beta.provision")),
        ],
        &[
            (
                "alpha.provision",
                procedure("alpha.provision", Operation::Provision).with_announcements([
                    announcement("tenant.alpha.created"),
                    announcement("tenant.alpha.ready"),
                ]),
            ),
            (
                "beta.provision",
                procedure("beta.provision", Operation::Provision)
                    .with_announcements([announcement("tenant.beta.created")]),
            ),
        ],
    )
}

#[test]
fn the_declared_set_is_ordered_by_procedure_then_by_declaration() {
    let events: Vec<String> = declared_manifest()
        .announcements()
        .into_iter()
        .map(|declared| declared.event().to_owned())
        .collect();
    assert_eq!(
        events,
        [
            "tenant.alpha.created",
            "tenant.alpha.ready",
            "tenant.beta.created"
        ]
    );
    let declared = declared_manifest().announcements();
    let procedures: Vec<&str> = declared.iter().map(|entry| entry.procedure()).collect();
    assert_eq!(
        procedures,
        ["alpha.provision", "alpha.provision", "beta.provision"]
    );
    let events: Vec<String> = declared
        .iter()
        .map(|entry| entry.event().to_owned())
        .collect();
    assert_eq!(
        events,
        [
            "tenant.alpha.created",
            "tenant.alpha.ready",
            "tenant.beta.created"
        ]
    );
}

#[test]
fn the_declared_set_is_deduplicated_on_the_declaration() {
    let mut manifest = declared_manifest();
    manifest.insert_procedure(
        "beta.provision",
        procedure("beta.provision", Operation::Provision)
            .with_announcements([announcement("tenant.alpha.created")]),
    );
    let events: Vec<String> = manifest
        .announcements()
        .into_iter()
        .map(|declared| declared.event().to_owned())
        .collect();
    assert_eq!(
        events,
        ["tenant.alpha.created", "tenant.alpha.ready"],
        "one event, one entry: the first declaration is the one kept"
    );

    // Same event, a different schema hint, is a different declaration - and both are carried.
    let mut two_schemas = Manifest::new();
    two_schemas.insert_procedure(
        "alpha.provision",
        procedure("alpha.provision", Operation::Provision)
            .with_announcements([announcement("tenant.alpha.created")]),
    );
    two_schemas.insert_procedure(
        "beta.provision",
        procedure("beta.provision", Operation::Provision).with_announcements([Announcement::new(
            "tenant.alpha.created",
        )
        .expect("an event")
        .with_schema("v2")
        .expect("a schema")]),
    );
    let declared = two_schemas.announcements();
    assert_eq!(declared.len(), 2);
    assert_eq!(declared[1].schema(), Some("v2"));
    assert!(declared[1].to_string().contains("@v2"));
}

#[test]
fn a_run_collects_only_what_it_earned() {
    let report = run_provision(
        &declared_manifest(),
        &Provisioner::new().answering("alpha", ids(&[])).erroring(
            "beta",
            converge_kernel::Fault::new("refused").expect("a fault"),
        ),
    );
    assert_eq!(
        report.announcements(),
        ["tenant.alpha.created", "tenant.alpha.ready"],
        "beta did not converge, so its declared event is not collected"
    );
    assert_eq!(
        declared_manifest().announcements().len(),
        3,
        "the declaration still says three"
    );
}

#[test]
fn a_run_deduplicates_on_the_event_name() {
    let mut manifest = declared_manifest();
    manifest.insert_procedure(
        "beta.provision",
        procedure("beta.provision", Operation::Provision)
            .with_announcements([announcement("tenant.alpha.created")]),
    );
    let report = run_provision(&manifest, &Provisioner::new());
    assert_eq!(
        report.announcements(),
        ["tenant.alpha.created", "tenant.alpha.ready"],
        "an event name is the emission unit, so the same name is collected once"
    );
}

#[test]
fn the_declared_order_does_not_depend_on_how_the_manifest_was_assembled() {
    let desired_states = [
        ("alpha", desired("alpha", &[], "alpha.provision")),
        ("beta", desired("beta", &[], "beta.provision")),
        ("gamma", desired("gamma", &[], "gamma.provision")),
        ("delta", desired("delta", &[], "delta.provision")),
    ];
    let procedures = [
        (
            "alpha.provision",
            procedure("alpha.provision", Operation::Provision)
                .with_announcements([announcement("tenant.alpha.created")]),
        ),
        (
            "beta.provision",
            procedure("beta.provision", Operation::Provision)
                .with_announcements([announcement("tenant.beta.created")]),
        ),
        (
            "gamma.provision",
            procedure("gamma.provision", Operation::Provision)
                .with_announcements([announcement("tenant.gamma.created")]),
        ),
        (
            "delta.provision",
            procedure("delta.provision", Operation::Provision)
                .with_announcements([announcement("tenant.delta.created")]),
        ),
    ];

    let orders = permutations(&[0, 1, 2, 3]);
    assert_eq!(orders.len(), 24);
    let mut answers: Vec<Vec<String>> = Vec::new();
    for order in orders {
        let mut permuted_desired = Vec::new();
        let mut permuted_procedures = Vec::new();
        for index in order {
            permuted_desired.push(desired_states[index].clone());
            permuted_procedures.push(procedures[index].clone());
        }
        let manifest = build(&permuted_desired, &permuted_procedures);
        answers.push(
            manifest
                .announcements()
                .into_iter()
                .map(|declared| declared.event().to_owned())
                .collect(),
        );
    }
    for answer in &answers {
        assert_eq!(
            answer, &answers[0],
            "the declared order depends on the insertion order"
        );
    }
    assert_eq!(
        answers[0],
        [
            "tenant.alpha.created",
            "tenant.beta.created",
            "tenant.delta.created",
            "tenant.gamma.created"
        ],
        "ordered by procedure name, not by event name and not by insertion"
    );
}

#[test]
fn the_reference_shape_declares_one_announcement_per_provisioning_step() {
    let declared = shipped().announcements();
    assert!(
        declared.len() >= 10,
        "ten provisioning steps each declare at least one event"
    );
    for entry in &declared {
        assert!(!entry.event().is_empty());
        assert_eq!(entry.announcement().event(), entry.event());
    }
}
