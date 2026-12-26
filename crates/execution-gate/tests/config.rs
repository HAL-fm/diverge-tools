//! Construction is the only place a bad configuration is answered, and it is answered there.
//!
//! Each case below is a configuration the crate refuses before a gate exists, so there is never a gate
//! to ask a question of that it could get wrong.

use execution_gate::{Config, ConfigError, DEFAULT_MAX_OUTPUT_BYTES, Mode};

#[test]
fn the_default_configuration_is_echo_and_armed_by_nothing() {
    let config = Config::default();
    assert_eq!(config.mode(), Mode::Echo);
    assert!(!config.mode().is_armed());
    assert_eq!(config.allowlist().count(), 0);
    assert_eq!(config.max_output_bytes(), DEFAULT_MAX_OUTPUT_BYTES);
}

#[test]
fn echo_is_the_mode_default_and_it_is_not_armed() {
    assert_eq!(Mode::default(), Mode::Echo);
    assert!(!Mode::default().is_armed());
    assert!(Mode::Execute.is_armed());
}

#[test]
fn a_mode_is_read_case_insensitively_with_surrounding_space_ignored() {
    for text in ["execute", "Execute", "EXECUTE", "  execute\n"] {
        assert_eq!(Mode::parse(text), Ok(Mode::Execute), "{text:?}");
    }
    for text in ["echo", "Echo", "\tECHO "] {
        assert_eq!(Mode::parse(text), Ok(Mode::Echo), "{text:?}");
    }
}

#[test]
fn a_malformed_mode_is_refused_rather_than_defaulted_to_echo() {
    for text in [
        "", "   ", "\n", "exec", "executed", "execute!", "dry-run", "armed", "on", "0",
    ] {
        let error = Mode::parse(text).expect_err("a malformed mode");
        assert_eq!(error.code(), "malformed_mode");
        assert!(!error.to_string().is_empty());
        assert!(Mode::parse(text).is_err(), "{text:?} parsed");
    }
}

#[test]
fn a_blank_allowlist_entry_is_refused() {
    let cases: [&[&str]; 4] = [&[""], &["read", "   "], &["\t\n"], &["read", "", "write"]];
    for entries in cases {
        let error = Config::execute(entries.iter().copied()).expect_err("a blank entry");
        assert_eq!(error.code(), "empty_allowlist_entry", "{entries:?}");
        // Also refused in echo mode: a blank entry is malformed whatever the mode.
        assert_eq!(
            Config::new(Mode::Echo, entries.iter().copied()).map_err(|error| error.code()),
            Err("empty_allowlist_entry")
        );
    }
}

#[test]
fn the_blank_entry_refusal_names_the_position() {
    let error = Config::execute(["read", "", "write"]).expect_err("a blank entry");
    assert_eq!(error, ConfigError::EmptyAllowlistEntry { index: 1 });
}

#[test]
fn a_padded_allowlist_entry_is_refused_rather_than_trimmed() {
    let error = Config::execute([" read "]).expect_err("a padded entry");
    assert_eq!(error.code(), "unnormalized_allowlist_entry");
    assert_eq!(
        error,
        ConfigError::UnnormalizedAllowlistEntry {
            index: 0,
            entry: " read ".to_owned()
        }
    );
}

#[test]
fn execute_with_nothing_allowlisted_is_a_contradictory_configuration() {
    let error = Config::execute(Vec::<String>::new()).expect_err("a contradictory config");
    assert_eq!(error.code(), "execute_without_allowlist");
    assert!(error.to_string().contains("empty allowlist"));

    // The same absence in echo mode is the safe default, and is valid: nothing is armed, so nothing can
    // contradict.
    assert_eq!(
        Config::new(Mode::Echo, Vec::<String>::new()),
        Ok(Config::echo())
    );
}

#[test]
fn an_allowlist_is_a_set_so_a_duplicate_is_not_an_error() {
    let config = Config::execute(["read", "read", "write"]).expect("a duplicate entry");
    assert_eq!(config.allowlist().collect::<Vec<_>>(), ["read", "write"]);
    // Order in the supplied list does not matter; the reported order is sorted.
    let reordered = Config::execute(["write", "read"]).expect("the same set");
    assert_eq!(config, reordered);
}

#[test]
fn an_allowlist_match_is_exact() {
    let config = Config::execute(["read"]).expect("a valid allowlist");
    assert!(config.allows("read"));
    for tool in ["Read", "read ", " read", "rea", "read-only", ""] {
        assert!(!config.allows(tool), "{tool:?} matched");
    }
}

#[test]
fn a_configuration_is_read_from_text_the_way_a_deployment_holds_it() {
    let config = Config::parse("execute", ["read"]).expect("a valid configuration");
    assert_eq!(config.mode(), Mode::Execute);
    assert!(config.allows("read"));

    assert_eq!(
        Config::parse("armed", ["read"]).map_err(|error| error.code()),
        Err("malformed_mode")
    );
}

#[test]
fn narrowing_the_output_cap_is_always_allowed_and_zero_is_defined() {
    let narrow = Config::echo().with_max_output_bytes(16);
    assert_eq!(narrow.max_output_bytes(), 16);
    let none = Config::echo().with_max_output_bytes(0);
    assert_eq!(none.max_output_bytes(), 0);
}

#[test]
fn every_configuration_error_carries_a_stable_code_and_a_message() {
    // These codes are what a startup failure is routed on; a rename is a breaking change, so they are
    // pinned here.
    let errors = [
        (
            ConfigError::MalformedMode {
                text: "x".to_owned(),
            },
            "malformed_mode",
        ),
        (
            ConfigError::EmptyAllowlistEntry { index: 0 },
            "empty_allowlist_entry",
        ),
        (
            ConfigError::UnnormalizedAllowlistEntry {
                index: 0,
                entry: " a ".to_owned(),
            },
            "unnormalized_allowlist_entry",
        ),
        (
            ConfigError::ExecuteWithoutAllowlist,
            "execute_without_allowlist",
        ),
    ];
    for (error, expected) in errors {
        assert_eq!(error.code(), expected);
        assert!(!error.to_string().is_empty(), "{expected} has no message");
    }
}
