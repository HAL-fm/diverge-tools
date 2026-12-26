//! The derivation rule: one declaration, one identity; a changed declaration, a changed identity.
//!
//! The rule is stated in `src/identity.rs` and these tests hold the crate to it. Every assertion is
//! made through the public surface - a procedure, its steps, its children, a lease - so what is
//! tested is the rule a caller gets and not a private helper.
//!
//! Two properties are checked separately, because they fail for different reasons:
//!
//! * **Determinism** - the same declaration built twice yields the same text, so nothing in the
//!   derivation reads a clock, a counter, a random source or any ambient state.
//! * **Injection** - declarations that differ anywhere yield different texts, so two declarations
//!   cannot share an identity. The encoding has to be length-prefixed for this: a plain
//!   concatenation would let a role of `ab` with a name of `c` collide with a role of `a` and a name
//!   of `bc`, and that pair is tested below.

use std::collections::BTreeSet;

use procedure_manifest::{
    Child, ChildIdentity, Hook, LeaseIdentity, Procedure, ProcedureIdentity, ROLE_AUTHORITY,
    ROLE_CRITERIA, ROLE_EVIDENCE, Refusal, Step, StepIdentity,
};

fn hook(role: &str, name: &str) -> Hook {
    Hook::new(role, name).expect("a declared hook")
}

fn step(name: &str, pre: &[(&str, &str)], post: &[(&str, &str)]) -> Step {
    let mut step = Step::new(name).expect("a declared step");
    for (role, hook_name) in pre {
        step = step
            .with_pre_hook(hook(role, hook_name))
            .expect("a pre-hook");
    }
    for (role, hook_name) in post {
        step = step
            .with_post_hook(hook(role, hook_name))
            .expect("a post-hook");
    }
    step
}

fn declaration() -> Procedure {
    let collect = step(
        "collect",
        &[(ROLE_AUTHORITY, "scope"), (ROLE_CRITERIA, "readiness")],
        &[(ROLE_EVIDENCE, "record")],
    )
    .with_child(Child::new("audit").expect("a child"))
    .expect("a child");
    let audit = step("audit", &[], &[(ROLE_EVIDENCE, "seal")]);
    Procedure::new("onboarding", [collect, audit]).expect("a declaration")
}

/// Every identity a declaration yields, as text, one per line of the derivation rule.
fn identities(procedure: &Procedure, holder: &str) -> Vec<String> {
    let mut all = vec![procedure.identity().as_str().to_owned()];
    for declared in procedure.steps() {
        let reference = procedure.step(declared.name()).expect("a declared step");
        all.push(reference.identity().as_str().to_owned());
        for child in reference.children() {
            all.push(child.identity().as_str().to_owned());
        }
        all.push(
            reference
                .lease(holder)
                .expect("a holder")
                .as_str()
                .to_owned(),
        );
    }
    all
}

/// The same declaration built twice derives the same identities, field for field.
///
/// This is the whole of the "no clock, no counter, no randomness, no ambient state" claim: the two
/// declarations are separate values built by separate calls, and nothing between them can differ
/// except the derivation itself.
#[test]
fn the_same_declaration_twice_gives_identical_identities() {
    let first = declaration();
    let second = declaration();

    assert_eq!(first.identity(), second.identity());
    assert_eq!(
        first.identity().as_str(),
        second.identity().as_str(),
        "the text, not only the value, is the same"
    );
    assert_eq!(
        identities(&first, "worker-1"),
        identities(&second, "worker-1")
    );

    // And a third build, after the first two have been read, still agrees.
    assert_eq!(
        identities(&declaration(), "worker-1"),
        identities(&first, "worker-1")
    );
}

/// A step identity is derived from the declaration and its own position, not from a name alone.
#[test]
fn a_step_identity_names_a_step_of_one_declaration() {
    let declared = declaration();
    let collect = declared.step("collect").expect("a declared step");
    let audit = declared.step("audit").expect("a declared step");

    assert_eq!(collect.index(), 0);
    assert_eq!(audit.index(), 1);
    assert_ne!(collect.identity(), audit.identity());
    assert_eq!(collect.procedure_id(), "onboarding");

    // The identity is the derivation of the procedure identity and the index, and a caller can
    // recompute it: the rule is not a secret kept inside the crate.
    assert_eq!(
        collect.identity(),
        &StepIdentity::of(declared.identity(), 0)
    );
    assert_eq!(audit.identity(), &StepIdentity::of(declared.identity(), 1));
}

/// A child identity is derived from the step, the child's position and the child procedure.
#[test]
fn a_child_identity_names_an_invocation() {
    let declared = declaration();
    let collect = declared.step("collect").expect("a declared step");
    let children = collect.children();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].procedure(), "audit");
    assert_eq!(children[0].index(), 0);
    assert_eq!(
        children[0].identity(),
        &ChildIdentity::of(collect.identity(), 0, "audit")
    );

    // The same child invoked from another step is another identity.
    let audit = declared.step("audit").expect("a declared step");
    assert_ne!(
        children[0].identity(),
        &ChildIdentity::of(audit.identity(), 0, "audit")
    );
}

/// A lease identity is derived from the step and the declared holder, so a second claim by one
/// holder is the same lease rather than a new one.
#[test]
fn a_lease_identity_names_one_holder_on_one_step() {
    let declared = declaration();
    let collect = declared.step("collect").expect("a declared step");

    let first = collect.lease("worker-1").expect("a holder");
    let again = collect.lease("worker-1").expect("a holder");
    let other = collect.lease("worker-2").expect("a holder");

    assert_eq!(first, again, "the same holder claims the same lease");
    assert_eq!(first, LeaseIdentity::of(collect.identity(), "worker-1"));
    assert_ne!(first, other, "two holders are two leases");
    assert_ne!(
        first,
        declared
            .step("audit")
            .expect("a declared step")
            .lease("worker-1")
            .expect("a holder"),
        "one holder on two steps is two leases"
    );
}

/// Each field of the declaration changes the identity it feeds.
///
/// One edit at a time against the same baseline, so a failure names the field that was not part of
/// the derivation rather than "something changed".
#[test]
fn a_changed_input_changes_the_identity() {
    let baseline = declaration();
    let baseline_text = baseline.identity().as_str().to_owned();
    let baseline_step = baseline
        .step("collect")
        .expect("a declared step")
        .identity()
        .as_str()
        .to_owned();
    let baseline_child = baseline
        .step("collect")
        .expect("a declared step")
        .children()[0]
        .identity()
        .as_str()
        .to_owned();
    let baseline_lease = baseline
        .step("collect")
        .expect("a declared step")
        .lease("worker-1")
        .expect("a holder")
        .as_str()
        .to_owned();

    struct Edit {
        what: &'static str,
        procedure: Procedure,
    }

    let collect = |pre: &[(&str, &str)], post: &[(&str, &str)]| {
        step("collect", pre, post)
            .with_child(Child::new("audit").expect("a child"))
            .expect("a child")
    };
    let audit = step("audit", &[], &[(ROLE_EVIDENCE, "seal")]);

    let edits = vec![
        Edit {
            what: "the procedure identifier",
            procedure: Procedure::new(
                "onboardin",
                [
                    collect(
                        &[(ROLE_AUTHORITY, "scope"), (ROLE_CRITERIA, "readiness")],
                        &[(ROLE_EVIDENCE, "record")],
                    ),
                    audit.clone(),
                ],
            )
            .expect("a declaration"),
        },
        Edit {
            what: "a step name",
            procedure: Procedure::new(
                "onboarding",
                [
                    collect(
                        &[(ROLE_AUTHORITY, "scope"), (ROLE_CRITERIA, "readiness")],
                        &[(ROLE_EVIDENCE, "record")],
                    ),
                    step("auditx", &[], &[(ROLE_EVIDENCE, "seal")]),
                ],
            )
            .expect("a declaration"),
        },
        Edit {
            what: "a hook role",
            procedure: Procedure::new(
                "onboarding",
                [
                    collect(
                        &[(ROLE_AUTHORITY, "scope"), (ROLE_CRITERIA, "readyness")],
                        &[(ROLE_EVIDENCE, "record")],
                    ),
                    audit.clone(),
                ],
            )
            .expect("a declaration"),
        },
        Edit {
            what: "a hook name",
            procedure: Procedure::new(
                "onboarding",
                [
                    collect(
                        &[(ROLE_AUTHORITY, "scope"), (ROLE_CRITERIA, "readiness2")],
                        &[(ROLE_EVIDENCE, "record")],
                    ),
                    audit.clone(),
                ],
            )
            .expect("a declaration"),
        },
        Edit {
            what: "the stage a hook is declared in",
            procedure: Procedure::new(
                "onboarding",
                [
                    collect(
                        &[
                            (ROLE_AUTHORITY, "scope"),
                            (ROLE_CRITERIA, "readiness"),
                            (ROLE_EVIDENCE, "record"),
                        ],
                        &[],
                    ),
                    audit.clone(),
                ],
            )
            .expect("a declaration"),
        },
        Edit {
            what: "the order of two hooks",
            procedure: Procedure::new(
                "onboarding",
                [
                    collect(
                        &[(ROLE_CRITERIA, "readiness"), (ROLE_AUTHORITY, "scope")],
                        &[(ROLE_EVIDENCE, "record")],
                    ),
                    audit.clone(),
                ],
            )
            .expect("a declaration"),
        },
        Edit {
            what: "an added post-hook",
            procedure: Procedure::new(
                "onboarding",
                [
                    collect(
                        &[(ROLE_AUTHORITY, "scope"), (ROLE_CRITERIA, "readiness")],
                        &[(ROLE_EVIDENCE, "record"), (ROLE_EVIDENCE, "seal")],
                    ),
                    audit.clone(),
                ],
            )
            .expect("a declaration"),
        },
        Edit {
            what: "a child procedure",
            procedure: Procedure::new(
                "onboarding",
                [
                    step(
                        "collect",
                        &[(ROLE_AUTHORITY, "scope"), (ROLE_CRITERIA, "readiness")],
                        &[(ROLE_EVIDENCE, "record")],
                    )
                    .with_child(Child::new("auditor").expect("a child"))
                    .expect("a child"),
                    audit.clone(),
                ],
            )
            .expect("a declaration"),
        },
        Edit {
            what: "the order of two steps",
            procedure: Procedure::new(
                "onboarding",
                [
                    audit.clone(),
                    collect(
                        &[(ROLE_AUTHORITY, "scope"), (ROLE_CRITERIA, "readiness")],
                        &[(ROLE_EVIDENCE, "record")],
                    ),
                ],
            )
            .expect("a declaration"),
        },
    ];

    for edit in edits {
        assert_ne!(
            edit.procedure.identity().as_str(),
            baseline_text.as_str(),
            "{} did not change the procedure identity",
            edit.what
        );
        // Because a step identity is built on the procedure identity, an edit anywhere reaches every
        // step: an identity that survived one would name a step no declaration describes.
        let edited = edit.procedure.step("collect").expect("a declared step");
        assert_ne!(
            edited.identity().as_str(),
            baseline_step.as_str(),
            "{} did not change the step identity",
            edit.what
        );
    }

    // The child identity and the lease identity move with the step they belong to.
    // One step instead of two: the child and the lease of `collect` move with the declaration.
    let edited = Procedure::new(
        "onboarding",
        [collect(
            &[(ROLE_AUTHORITY, "scope"), (ROLE_CRITERIA, "readiness")],
            &[(ROLE_EVIDENCE, "record")],
        )],
    )
    .expect("a declaration");
    let edited_step = edited.step("collect").expect("a declared step");
    assert_ne!(
        edited_step.children()[0].identity().as_str(),
        baseline_child.as_str()
    );
    assert_ne!(
        edited_step.lease("worker-1").expect("a holder").as_str(),
        baseline_lease.as_str()
    );
}

/// Length prefixes, not concatenation: a field boundary cannot shift.
///
/// `("ab", "c")` and `("a", "bc")` carry the same bytes in the same order, and a concatenation would
/// give them one identity. The two cases differ only in where the boundary falls, so a test that
/// passes here says the boundary is in the encoding and not in the reader's head.
#[test]
fn a_shifted_field_boundary_is_a_different_identity() {
    let wide = Procedure::new("onboarding", [step("collect", &[("ab", "c")], &[])])
        .expect("a declaration");
    let narrow = Procedure::new("onboarding", [step("collect", &[("a", "bc")], &[])])
        .expect("a declaration");
    assert_ne!(wide.identity(), narrow.identity());

    let left = Procedure::new("ab", [step("c", &[], &[])]).expect("a declaration");
    let right = Procedure::new("a", [step("bc", &[], &[])]).expect("a declaration");
    assert_ne!(left.identity(), right.identity());
}

/// Identities of different kinds never agree, and one kind cannot be read as another.
#[test]
fn the_five_kinds_are_separate() {
    let declared = declaration();
    let reference = declared.step("collect").expect("a declared step");
    let step_text = reference.identity().as_str().to_owned();
    let child_text = reference.children()[0].identity().as_str().to_owned();
    let lease_text = reference
        .lease("worker-1")
        .expect("a holder")
        .as_str()
        .to_owned();

    assert_ne!(step_text, child_text);
    assert_ne!(step_text, lease_text);
    assert_ne!(child_text, lease_text);

    assert!(StepIdentity::parse(child_text.as_str()).is_err());
    assert!(StepIdentity::parse(lease_text.as_str()).is_err());
    assert!(ChildIdentity::parse(step_text.as_str()).is_err());
    assert!(LeaseIdentity::parse(step_text.as_str()).is_err());
    assert!(ProcedureIdentity::parse(step_text.as_str()).is_err());
}

/// A family of declarations yields one identity per thing derived, with no collision anywhere.
///
/// The set is keyed by the text and every insertion is checked, so a collision fails at the pair
/// that produced it rather than as a count that is one short.
#[test]
fn a_family_of_declarations_never_collides() {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut total = 0usize;

    for procedure_index in 0..4 {
        for step_index in 0..2 {
            let first = step(
                &format!("step-{step_index}"),
                &[(ROLE_AUTHORITY, "scope")],
                &[(ROLE_EVIDENCE, "record")],
            )
            .with_child(Child::new(format!("child-{procedure_index}")).expect("a child"))
            .expect("a child");
            let second = step(
                &format!("other-{step_index}"),
                &[(ROLE_CRITERIA, "readiness")],
                &[],
            );
            let procedure = Procedure::new(format!("proc-{procedure_index}"), [first, second])
                .expect("a declaration");

            for identity in identities(&procedure, "worker-a") {
                assert!(
                    seen.insert(identity.clone()),
                    "two declarations share the identity {identity}"
                );
                total += 1;
            }
        }
    }

    // Four procedures, two variants each. Per declaration: one procedure identity, then for
    // `step-{n}` its identity, one child and one lease, and for `other-{n}` its identity and one
    // lease.
    assert_eq!(total, 4 * 2 * (1 + 3 + 2));
    assert_eq!(seen.len(), total);
}

/// An identity reads back as what it was written as, and only in the form it was written in.
#[test]
fn an_identity_round_trips_through_its_text() {
    let declared = declaration();
    let reference = declared.step("collect").expect("a declared step");

    assert_eq!(
        StepIdentity::parse(reference.identity().as_str()),
        Ok(reference.identity().clone())
    );
    assert_eq!(
        ProcedureIdentity::parse(declared.identity().as_str()),
        Ok(declared.identity().clone())
    );

    // A leading zero, a length that overruns, trailing bytes and a space inside a field are all
    // refused: the text has one spelling, so one declaration has one identity.
    for text in [
        "procedure/v1/01:1:a".to_owned(),
        "procedure/v1/1:9:a".to_owned(),
        "procedure/v1/1:1:a b".to_owned(),
        "procedure/v1/1:1:a9:x".to_owned(),
        "procedure/v1/".to_owned(),
        "procedure/v2/1:1:a".to_owned(),
        "procedure/v1/1:1".to_owned(),
        "procedure/v1/1:1:a/".to_owned(),
    ] {
        let refused = ProcedureIdentity::parse(text.clone()).expect_err("a refusal");
        assert_eq!(refused.code(), "invalid_identity");
        assert_eq!(
            refused,
            Refusal::InvalidIdentity {
                kind: "procedure",
                text,
            }
        );
    }
}

/// Every identity is printable ASCII with no space, so it survives a log line, a file name and a
/// store key unchanged.
#[test]
fn an_identity_is_printable_ascii_with_no_space() {
    let declared = declaration();
    for identity in identities(&declared, "worker-1") {
        assert!(
            identity.bytes().all(|byte| (0x21..=0x7e).contains(&byte)),
            "{identity} is not printable ASCII without spaces"
        );
        assert!(
            identity.contains("/v1/"),
            "{identity} carries no version tag"
        );
    }
}

/// A holder that is not a token is refused rather than encoded.
#[test]
fn a_holder_that_is_not_a_token_is_refused() {
    let declared = declaration();
    let reference = declared.step("collect").expect("a declared step");

    for holder in ["", "   ", "\t"] {
        let refused = reference.lease(holder).expect_err("a refusal");
        assert_eq!(refused.code(), "empty_field");
    }
    for holder in ["worker 1", "worker\t1", "worker\n1"] {
        let refused = reference.lease(holder).expect_err("a refusal");
        assert_eq!(refused.code(), "invalid_token");
    }
    let long = "w".repeat(procedure_manifest::TOKEN_MAX_BYTES + 1);
    assert_eq!(
        reference.lease(&long).expect_err("a refusal").code(),
        "invalid_token"
    );
}
