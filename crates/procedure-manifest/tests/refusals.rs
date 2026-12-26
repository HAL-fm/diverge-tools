//! Every refusal this crate can answer, reachable through the surface, with a stable code.
//!
//! A refusal is consumed by a caller that has to route it, so the code is a contract: one code per
//! reason, none of them empty, and a message a person can read. The table below builds each one the
//! way a caller would and checks the code, so a variant that stopped being reachable - or that
//! started sharing a code with another - fails here rather than in somebody's routing table.

use std::collections::BTreeSet;

use procedure_manifest::{
    BackflowEntry, BackflowStore, Child, Fault, Hook, HookRunner, MemoryBackflow, Procedure,
    Refusal, Runner, Stage, Step, StepBody, StepIdentity, StepRef, StoreError,
};

fn refused<T>(result: Result<T, Refusal>) -> Refusal {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(refusal) => refusal,
    }
}

/// A store that fails every call, so the "the queue could not be written" refusal is reachable.
struct Broken;

impl BackflowStore for Broken {
    fn enqueue(&self, _entry: BackflowEntry) -> Result<(), StoreError> {
        Err(StoreError::new("the queue is unreachable"))
    }

    fn drain(&self) -> Result<Vec<BackflowEntry>, StoreError> {
        Err(StoreError::new("the queue is unreachable"))
    }

    fn queued(&self) -> Result<usize, StoreError> {
        Err(StoreError::new("the queue is unreachable"))
    }
}

struct QuietHooks;

impl HookRunner for QuietHooks {
    fn run(&self, _step: &StepRef<'_>, _stage: Stage, _hook: &Hook) -> Result<(), Fault> {
        Ok(())
    }
}

struct Faults;

impl StepBody for Faults {
    fn perform(&self, _step: &StepRef<'_>) -> Result<(), Fault> {
        Err(Fault::new("no_readings").expect("a fault"))
    }
}

/// The eleven refusals, each produced by the call that answers it.
#[test]
fn every_refusal_code_is_reachable() {
    let mut seen: Vec<Refusal> = Vec::new();

    seen.push(refused(Step::new("")));

    seen.push(refused(Step::new("NotASlug")));

    let declared = Procedure::new("onboarding", [Step::new("collect").expect("a step")])
        .expect("a declaration");
    seen.push(refused(
        declared
            .step("collect")
            .expect("a declared step")
            .lease("two words"),
    ));

    seen.push(refused(StepIdentity::parse("step/v1/not-a-field-list")));

    seen.push(refused(Procedure::new("onboarding", [])));

    seen.push(refused(Procedure::new(
        "onboarding",
        [
            Step::new("collect").expect("a step"),
            Step::new("collect").expect("a step"),
        ],
    )));

    seen.push(refused(
        Step::new("collect")
            .expect("a step")
            .with_pre_hook(Hook::new("authority", "scope").expect("a hook"))
            .expect("a pre-hook")
            .with_post_hook(Hook::new("evidence", "scope").expect("a hook")),
    ));

    seen.push(refused(
        Step::new("collect")
            .expect("a step")
            .with_child(Child::new("audit").expect("a child"))
            .expect("a child")
            .with_child(Child::new("audit").expect("a child")),
    ));

    seen.push(refused(declared.step("collectt")));

    seen.push(Refusal::from(StoreError::new("the queue is unreachable")));

    let broken = Broken;
    let runner = Runner::new(&declared, &broken);
    seen.push(refused(runner.run("collect", &QuietHooks, &Faults)));

    // And the in-memory queue answers its own failures the same way a durable one owes.
    let queue = MemoryBackflow::new();
    let fine = Runner::new(&declared, &queue);
    fine.run("collect", &QuietHooks, &Faults)
        .expect("a failure");
    assert_eq!(queue.queued().expect("a readable queue"), 1);

    let codes: Vec<&'static str> = seen.iter().map(Refusal::code).collect();
    assert_eq!(codes.len(), 11, "one case per refusal");
    let unique: BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), codes.len(), "no two refusals share a code");
    assert!(unique.iter().all(|code| !code.is_empty()));

    for refusal in &seen {
        let message = refusal.to_string();
        assert!(!message.is_empty(), "{} has no message", refusal.code());
        assert!(
            message.bytes().all(|byte| byte.is_ascii()),
            "{} has a non-ASCII message",
            refusal.code()
        );
    }
}

/// The codes are the ones a caller may have written a routing table against.
#[test]
fn the_codes_are_the_documented_strings() {
    let expected = [
        "empty_field",
        "invalid_name",
        "invalid_token",
        "invalid_identity",
        "no_steps",
        "duplicate_step",
        "duplicate_hook",
        "duplicate_child",
        "undeclared_step",
        "store_failure",
        "backflow_unrecorded",
    ];
    let declared = Procedure::new("onboarding", [Step::new("collect").expect("a step")])
        .expect("a declaration");

    let produced = [
        refused(Step::new("")).code(),
        refused(Step::new("NotASlug")).code(),
        refused(
            declared
                .step("collect")
                .expect("a declared step")
                .lease("two words"),
        )
        .code(),
        refused(StepIdentity::parse("step/v1/x")).code(),
        refused(Procedure::new("onboarding", [])).code(),
        refused(Procedure::new(
            "onboarding",
            [
                Step::new("collect").expect("a step"),
                Step::new("collect").expect("a step"),
            ],
        ))
        .code(),
        refused(
            Step::new("collect")
                .expect("a step")
                .with_pre_hook(Hook::new("authority", "scope").expect("a hook"))
                .expect("a pre-hook")
                .with_post_hook(Hook::new("evidence", "scope").expect("a hook")),
        )
        .code(),
        refused(
            Step::new("collect")
                .expect("a step")
                .with_child(Child::new("audit").expect("a child"))
                .expect("a child")
                .with_child(Child::new("audit").expect("a child")),
        )
        .code(),
        refused(declared.step("collectt")).code(),
        Refusal::from(StoreError::new("down")).code(),
        {
            let broken = Broken;
            let runner = Runner::new(&declared, &broken);
            refused(runner.run("collect", &QuietHooks, &Faults)).code()
        },
    ];

    assert_eq!(produced, expected);
}

/// A refusal that names what was wrong says which field it was wrong in.
#[test]
fn a_refusal_names_the_field_it_refused() {
    assert_eq!(
        refused(Step::new("")),
        Refusal::EmptyField("step name".to_owned())
    );
    assert_eq!(
        refused(Hook::new("Authority", "scope")),
        Refusal::InvalidName {
            kind: "role".to_owned(),
            name: "Authority".to_owned(),
        }
    );
    assert_eq!(
        refused(
            Procedure::new("onboarding", [Step::new("collect").expect("a step")])
                .expect("a declaration")
                .step("collect")
                .expect("a declared step")
                .lease("two words")
        ),
        Refusal::InvalidToken {
            field: "holder".to_owned(),
            token: "two words".to_owned(),
        }
    );
    assert_eq!(
        refused(StepIdentity::parse("lease/v1/1:1:a")),
        Refusal::InvalidIdentity {
            kind: "step",
            text: "lease/v1/1:1:a".to_owned(),
        }
    );
}
