//! The grammar on its own: what it refuses to be built from, and what it says about one identifier.
//!
//! The identifier vectors live here as well as in `tests/vectors.rs` because the grammar is public:
//! a caller can classify an identifier without checking any records, and the answers it gets are
//! the ones the check uses.

use placement_check::{Grammar, GrammarFault, IdFault, IdRole, IdVerdict, Segment};

fn neutral() -> Grammar {
    Grammar::neutral()
}

fn canonical(role: IdRole) -> IdVerdict {
    IdVerdict::Canonical { role }
}

fn non_canonical(fault: IdFault) -> IdVerdict {
    IdVerdict::NonCanonical { fault }
}

#[test]
fn the_neutral_grammar_is_one_a_caller_could_have_built() {
    assert_eq!(
        Grammar::new("net", "intranet", "host").ok(),
        Some(Grammar::neutral())
    );
    assert_eq!(neutral().prefix(), "net");
    assert_eq!(neutral().intranet_role(), "intranet");
    assert_eq!(neutral().host_role(), "host");
}

#[test]
fn the_name_alphabet_is_exactly_the_one_the_pattern_declares() {
    for id in [
        "net:intranet:a",
        "net:intranet:9a",
        "net:intranet:a_b",
        "net:intranet:a.b",
        "net:intranet:a-b",
        "net:intranet:a0._-z",
        "net:host:h1",
    ] {
        assert!(
            neutral().classify(id).is_canonical(),
            "{id:?} is a canonical identifier"
        );
    }
    for id in [
        "net:intranet:",
        "net:intranet:A",
        "net:intranet:.a",
        "net:intranet:-a",
        "net:intranet:_a",
        "net:intranet:a:b",
        "net:intranet:a b",
        "net:intranet:a\n",
        "net:intranet:a\nb",
        "net:intranet:a ",
    ] {
        assert_eq!(
            neutral().classify(id),
            non_canonical(IdFault::Name),
            "{id:?} fails on its name"
        );
    }
}

#[test]
fn the_prefix_is_matched_whole() {
    for id in [
        "netx:intranet:a",
        "ne:intranet:a",
        ":intranet:a",
        "",
        "net",
        "net:",
    ] {
        let verdict = neutral().classify(id);
        assert!(
            !verdict.is_canonical(),
            "{id:?} is not a canonical identifier"
        );
    }
    assert_eq!(
        neutral().classify("netx:intranet:a"),
        non_canonical(IdFault::Prefix)
    );
    assert_eq!(neutral().classify("net"), non_canonical(IdFault::Prefix));
    // `net:` leaves a role that is present and empty, which is a role fault: the name is not
    // reached until the role is one the grammar declares.
    assert_eq!(neutral().classify("net:"), non_canonical(IdFault::Role));
}

#[test]
fn the_first_part_that_fails_is_the_one_reported() {
    assert_eq!(
        neutral().classify("other:network:A"),
        non_canonical(IdFault::Prefix)
    );
    assert_eq!(
        neutral().classify("net:network:A"),
        non_canonical(IdFault::Role)
    );
    assert_eq!(
        neutral().classify("net:intranet:A"),
        non_canonical(IdFault::Name)
    );
}

#[test]
fn the_role_is_carried_not_bound() {
    // Both roles are canonical in either spelling; which collection they belong in is the check's
    // question, not the grammar's (gotcha 5).
    assert_eq!(
        neutral().classify("net:intranet:a"),
        canonical(IdRole::Intranet)
    );
    assert_eq!(neutral().classify("net:host:a"), canonical(IdRole::Host));
    assert_eq!(neutral().classify("net:network:a").role(), None);
    assert_eq!(
        neutral().classify("net:network:a").fault(),
        Some(IdFault::Role)
    );
}

#[test]
fn a_custom_grammar_is_a_different_vocabulary() {
    let custom = Grammar::new("acme", "network", "machine");
    assert!(custom.is_ok());
    let Ok(custom) = custom else {
        return;
    };
    assert_eq!(
        custom.classify("acme:network:a"),
        canonical(IdRole::Intranet)
    );
    assert_eq!(custom.classify("acme:machine:h1"), canonical(IdRole::Host));
    // The neutral vocabulary is another deployment's, so it is refused here.
    assert_eq!(
        custom.classify("net:intranet:a"),
        non_canonical(IdFault::Prefix)
    );
    assert_eq!(
        custom.classify("acme:intranet:a"),
        non_canonical(IdFault::Role)
    );
}

#[test]
fn a_grammar_with_an_empty_segment_is_refused() {
    for (prefix, intranet_role, host_role, segment) in [
        ("", "intranet", "host", Segment::Prefix),
        ("net", "", "host", Segment::IntranetRole),
        ("net", "intranet", "", Segment::HostRole),
    ] {
        let fault = Grammar::new(prefix, intranet_role, host_role);
        assert_eq!(
            fault,
            Err(GrammarFault::EmptySegment { segment }),
            "{prefix:?}/{intranet_role:?}/{host_role:?}"
        );
    }
    assert_eq!(
        Grammar::new("", "intranet", "host").err().map(|f| f.code()),
        Some("empty_segment")
    );
}

#[test]
fn a_grammar_segment_carrying_the_separator_is_refused() {
    for (prefix, intranet_role, host_role, segment) in [
        ("ne:t", "intranet", "host", Segment::Prefix),
        ("net", "intra:net", "host", Segment::IntranetRole),
        ("net", "intranet", "ho:st", Segment::HostRole),
    ] {
        assert_eq!(
            Grammar::new(prefix, intranet_role, host_role),
            Err(GrammarFault::HasSeparator { segment })
        );
    }
    assert_eq!(
        Grammar::new("ne:t", "intranet", "host")
            .err()
            .map(|f| f.code()),
        Some("has_separator")
    );
}

#[test]
fn a_grammar_segment_that_is_not_a_token_is_refused() {
    for (prefix, intranet_role, host_role, segment) in [
        ("net work", "intranet", "host", Segment::Prefix),
        ("net", "intranet\t", "host", Segment::IntranetRole),
        ("net", "intranet", "h\u{e9}st", Segment::HostRole),
    ] {
        assert_eq!(
            Grammar::new(prefix, intranet_role, host_role),
            Err(GrammarFault::NotPrintable { segment })
        );
    }
    assert_eq!(
        Grammar::new("net work", "intranet", "host")
            .err()
            .map(|f| f.code()),
        Some("not_printable")
    );
}

#[test]
fn a_grammar_whose_roles_collide_is_refused() {
    assert_eq!(
        Grammar::new("net", "node", "node"),
        Err(GrammarFault::RolesCollide)
    );
    assert_eq!(
        Grammar::new("net", "node", "node").err().map(|f| f.code()),
        Some("roles_collide")
    );
}

#[test]
fn every_grammar_fault_renders_one_line() {
    for fault in [
        GrammarFault::EmptySegment {
            segment: Segment::Prefix,
        },
        GrammarFault::NotPrintable {
            segment: Segment::IntranetRole,
        },
        GrammarFault::HasSeparator {
            segment: Segment::HostRole,
        },
        GrammarFault::RolesCollide,
    ] {
        let rendered = fault.to_string();
        assert!(rendered.is_ascii(), "{rendered:?}");
        assert_eq!(rendered.lines().count(), 1, "{rendered:?}");
    }
}
