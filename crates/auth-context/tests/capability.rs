//! The capability arithmetic, named as the reference's tests named it.

mod support;

use auth_context::{CapabilityTable, Grant, capabilities_for, command_allowed};

use support::table;

// ported: tests/test_auth_context.py::TestCapabilities::test_captain_reaches_furthest
#[test]
fn the_lead_role_reaches_furthest() {
    assert_eq!(capabilities_for(["lead"], &table()).depth, 9);
}

// ported: tests/test_auth_context.py::TestCapabilities::test_unknown_roles_grant_nothing_beyond_public
#[test]
fn unknown_roles_grant_nothing_beyond_the_default() {
    let caps = capabilities_for(["nobody", "also-nobody"], &table());
    assert_eq!(caps.depth, 1, "the default role's depth");
    assert_eq!(caps.context_cap_tokens, 8_000);
    assert!(caps.granted_by.is_empty(), "{:?}", caps.granted_by);
}

// ported: tests/test_auth_context.py::TestCapabilities::test_roles_union_rather_than_sum
#[test]
fn roles_union_rather_than_sum() {
    let caps = capabilities_for(["tester", "lead"], &table());
    assert_eq!(caps.depth, 9, "the maximum, not the total");
    assert_eq!(caps.context_cap_tokens, 26_000);
    assert_eq!(
        caps.granted_by,
        vec!["lead".to_owned(), "tester".to_owned()],
        "both roles are named, sorted"
    );
    assert_eq!(
        caps.commands.iter().cloned().collect::<Vec<_>>(),
        vec!["*", "/search find", "/story plan"],
        "the union, sorted"
    );
}

// ported: tests/test_auth_context.py::TestCapabilities::test_role_names_are_case_tolerant
#[test]
fn role_names_are_case_tolerant() {
    assert_eq!(
        capabilities_for(["CAPTAIN"], &table()).depth,
        1,
        "the reference had no such role"
    );
    assert_eq!(capabilities_for(["LEAD"], &table()).depth, 9);
    assert_eq!(
        capabilities_for(["  lead  "], &table()).depth,
        9,
        "and trimmed"
    );
    assert_eq!(
        capabilities_for([" LEaD "], &table()).granted_by,
        vec!["lead".to_owned()]
    );
}

#[test]
fn the_wildcard_allows_every_command() {
    let caps = capabilities_for(["officers"], &table());
    assert!(command_allowed("/anything at all", &caps));
    assert!(command_allowed("", &caps));
}

#[test]
fn a_grant_allows_its_exact_command_or_its_first_word() {
    // The reference's rule: `command in allowed or head in allowed`. The arguments are part of the command, so
    // a family of commands is granted by its first word rather than by prefix.
    let caps = capabilities_for(["tester"], &table());
    assert!(command_allowed("/search find", &caps));
    assert!(!command_allowed("/search find --all", &caps));
    assert!(
        !command_allowed("/search", &caps),
        "the head is not granted on its own"
    );
    assert!(command_allowed("/story plan", &caps));

    let family = CapabilityTable::new()
        .with_grant("family", Grant::new(1, 1000, vec!["/search".to_owned()]));
    let caps = capabilities_for(["family"], &family);
    assert!(command_allowed("/search", &caps));
    assert!(command_allowed("/search anything at all", &caps));
    assert!(
        !command_allowed("/searching", &caps),
        "a prefix is not a head token"
    );
}

#[test]
fn the_table_is_data_with_no_built_in_roles() {
    // The reference shipped four roles compiled in. A public crate carrying them would have decided who its
    // users are.
    let empty = CapabilityTable::new();
    assert_eq!(empty.roles().count(), 0);
    assert!(empty.get("lead").is_none());
    assert_eq!(empty.default_role(), None);
    let caps = capabilities_for(["lead", "tester"], &empty);
    assert_eq!(caps.depth, 0, "nothing grants anything");
    assert!(!command_allowed("/search find", &caps));

    let custom = CapabilityTable::new()
        .with_grant("auditor", Grant::new(3, 4000, vec!["/inspect".to_owned()]))
        .with_default_role("auditor");
    assert_eq!(custom.roles().collect::<Vec<_>>(), vec!["auditor"]);
    assert_eq!(capabilities_for(["nobody"], &custom).depth, 3);
    assert!(command_allowed(
        "/inspect",
        &capabilities_for(["nobody"], &custom)
    ));
}

#[test]
fn a_role_that_grants_zero_depth_counts_as_no_grant() {
    // The reference's condition was `if not depth and not cap` — a role granting depth 0 and cap 0 is
    // indistinguishable from no role at all, and falls back to the default. That is a quirk, and it is kept.
    let table = CapabilityTable::new()
        .with_grant("ghost", Grant::new(0, 0, vec![]))
        .with_grant("real", Grant::new(1, 10, vec!["/x".to_owned()]))
        .with_default_role("real");
    let caps = capabilities_for(["ghost"], &table);
    assert_eq!(caps.depth, 1, "the default applied");
    assert!(
        caps.granted_by.is_empty(),
        "and it is not reported as a grant"
    );
}
