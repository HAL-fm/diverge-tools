//! The no-follow invariant: what passes, what is refused, and with which code.
//!
//! ported: `tests/test_shadow.py::TestZeroAttestationSecurityInvariants`. Two of the source's three
//! cases check its *write* paths - a normalisation that refused a shadow target and a fan-out that
//! recorded it as failed. This crate has no write path at all, so the same refusal is the action
//! guard's, and that is what those two cases are ported as: the guard refuses a write, with the code
//! `action_not_declared`.

use shadow_ingest::{Action, check};

#[test]
fn the_actions_the_reference_forbade_are_refused() {
    // ported: test_shadow.py::TestZeroAttestationSecurityInvariants::
    // test_verify_zero_attestation_raises_on_forbidden_actions
    for name in [
        "follow",
        "send_follow_activity",
        "subscribe_webhook",
        "add_contact",
    ] {
        let refusal = check(name).expect_err("a write is not a read");
        assert_eq!(refusal.code(), "action_not_declared", "{name}");
        assert_eq!(refusal.action(), name);
    }

    // Ingestion is a read, and the reference permitted it too.
    assert_eq!(check("ingest"), Ok(Action::Ingest));
}

#[test]
fn an_unlisted_action_is_refused() {
    // gotcha 3: the reference's check was a denylist of four names, so everything it had not thought
    // of passed - `post`, `like`, `reply`, a padded spelling, a case variant.
    for name in [
        "post", "like", "reply", "share", "boost", "dm", "follow ", " follow", "follow\n",
        "follower", "read", "", "   ",
    ] {
        let refusal = check(name).expect_err(name);
        assert!(
            matches!(refusal.code(), "action_not_declared" | "empty_action"),
            "{name}: {}",
            refusal.code()
        );
    }

    // The one trailing-space spelling that a denylist would have let through is refused by an
    // allow-list, and refused by name rather than repaired into `follow`.
    let refusal = check("follow ").expect_err("a padded name is not the name");
    assert_eq!(refusal.code(), "action_not_declared");
    assert_eq!(refusal.action(), "follow ");
}

#[test]
fn a_write_to_a_shadow_target_is_refused() {
    // ported: test_shadow.py::TestZeroAttestationSecurityInvariants::test_normalize_rejects_shadow_target
    //
    // The source refused a shadow target in its normalisation step, because that was the first place
    // a write could start: the target landed in `failed_targets` with an error saying it is
    // read-only. This crate has no normalisation and no write stage, so the same refusal is the
    // action guard's, and the reason it gives says the same thing.
    let refusal = check("publish").expect_err("a write is not a read");
    assert_eq!(refusal.code(), "action_not_declared");
    let message = refusal.to_string();
    assert!(message.contains("never followed"), "{message}");
    assert!(message.contains("written to"), "{message}");
}

#[test]
fn a_publish_to_a_shadow_target_is_refused_rather_than_reported_as_failed() {
    // ported: test_shadow.py::TestZeroAttestationSecurityInvariants::test_fanout_refuses_shadow_target
    //
    // The source's fan-out resolved a shadow target to a per-target `failed` result, so a caller
    // could read a write attempt as a partial publication. Here the action never gets that far: it
    // is refused before anything is attempted, with one stable code, and there is no per-target
    // status to mistake for progress.
    for name in ["publish", "publish_post", "write"] {
        let refusal = check(name).expect_err("a write is not a read");
        assert_eq!(refusal.code(), "action_not_declared", "{name}");
    }
}

#[test]
fn the_allow_list_is_exactly_the_declared_reads() {
    // The invariant is "only declared reads pass". Adding a write to this list is the only way to
    // widen it, so the list is asserted, in order, by name.
    assert_eq!(Action::ALL.len(), 2);
    assert_eq!(
        Action::ALL.map(Action::name),
        ["read-public", "ingest"],
        "the declared allow-list changed"
    );
    for action in Action::ALL {
        assert!(!action.is_write());
        assert_eq!(Action::parse(action.name()), Some(action));
        assert_eq!(check(action.name()), Ok(action));
    }
}

#[test]
fn case_is_folded_and_whitespace_is_not() {
    // An allow-list compares a name against a declared one. Case folding is stated; trimming is not,
    // because trimming is how a denylist is defeated.
    assert_eq!(Action::parse("INGEST"), Some(Action::Ingest));
    assert_eq!(Action::parse("Ingest"), Some(Action::Ingest));
    assert_eq!(Action::parse("READ-PUBLIC"), Some(Action::ReadPublic));
    assert_eq!(Action::parse(" ingest"), None);
    assert_eq!(Action::parse("ingest "), None);
    assert_eq!(
        Action::parse("read_public"),
        None,
        "the separator is not a name"
    );
    assert_eq!(check("").expect_err("an empty name").code(), "empty_action");
    assert_eq!(
        check("  \t ").expect_err("a blank name").code(),
        "empty_action"
    );
}
