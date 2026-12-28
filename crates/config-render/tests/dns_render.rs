//! The resolver configuration renderer, ported from the reference's acceptance tests.
//!
//! The point of these tests is not that the renderer emits well-formed configuration. It is that the
//! renderer reproduces the records the live resolver answers, from records rather than from the file
//! itself, and refuses the records it cannot reproduce.
//!
//! Citations name the reference's script and test function. Where a symbol in the reference carried a
//! product name, both the file and the test function are given a neutral name here: the identity-plane
//! renderer is cited as `render_identity.py` and its key-less-agent test as
//! `test_an_agent_without_a_plane_key`.

mod common;

use std::collections::BTreeMap;

use config_render::{
    AccessAction, AccessRule, Alias, AliasGroup, DnsDeployment, HostRecord, Port, Profile, Scope,
    ServerWiring, Ttl, dns,
};

fn render_one(
    deployment: &DnsDeployment,
    profile: &Profile,
    host: HostRecord,
    aliases: Vec<AliasGroup>,
) -> config_render::DnsRender {
    dns::render(deployment, profile, &[host], &aliases).expect("one host renders")
}

fn host(id: &str, fqdn: &str, overlay: &str) -> HostRecord {
    HostRecord {
        id: id.to_owned(),
        fqdn: fqdn.to_owned(),
        lan_name: None,
        zone: "overlay.example.".to_owned(),
        addresses: BTreeMap::from([("overlay".to_owned(), overlay.to_owned())]),
        scopes: BTreeMap::from([(
            "overlay".to_owned(),
            Scope {
                publish: true,
                ptr: None,
            },
        )]),
    }
}

// ported: render_dns.py tests/test_render_dns.py::test_expected_record_counts
#[test]
fn expected_record_counts() {
    let render = common::resolver_render();
    let overlay = common::view_block(&render.text, "overlay");
    let lan = common::view_block(&render.text, "lan");
    assert_eq!(common::local_data(overlay).len(), 21);
    assert_eq!(common::local_data(lan).len(), 17);
    assert_eq!(common::local_ptr(overlay).len(), 5);
    assert_eq!(common::local_ptr(lan).len(), 3);
}

// ported: render_dns.py tests/test_render_dns.py::test_view_headers_name_one_root_each
#[test]
fn view_headers_name_one_root_each() {
    let render = common::resolver_render();
    let overlay = common::view_block(&render.text, "overlay");
    let lan = common::view_block(&render.text, "lan");
    assert!(overlay.contains("local-zone: \"overlay.example.\" static"));
    assert!(!overlay.contains("local-zone: \"lan.example.\" static"));
    assert!(lan.contains("local-zone: \"lan.example.\" static"));
    assert!(!lan.contains("local-zone: \"overlay.example.\" static"));
}

// ported: render_dns.py tests/test_render_dns.py::test_render_is_deterministic
#[test]
fn render_is_deterministic() {
    let first = common::resolver_render();
    let second = common::resolver_render();
    assert_eq!(first.text, second.text);
}

// ported: render_dns.py tests/test_render_dns.py::test_prodesk_mini_record_alone
#[test]
fn one_host_record_alone() {
    let hosts = common::hosts();
    let app_host = hosts.get(4).cloned().expect("the application host");
    let render = render_one(
        &common::resolver_deployment(),
        &common::profile(),
        app_host,
        common::aliases(),
    );
    let data = common::local_data(&render.text);
    // overlay: canonical plus seven aliases. LAN: LAN name plus six aliases, because the fully
    // qualified alias is overlay only.
    assert_eq!(
        data.iter()
            .filter(|line| line.contains("192.0.2.8"))
            .count(),
        8
    );
    assert_eq!(
        data.iter()
            .filter(|line| line.contains("198.51.100.157"))
            .count(),
        7
    );
    assert!(!data.iter().any(|line| line.contains("social")));
    assert!(!data.iter().any(|line| line.contains("192.0.2.3")));
}

// ported: render_dns.py tests/test_render_dns.py::test_direct_hosts_have_home_arpa_names_in_lan_only
#[test]
fn direct_hosts_have_lan_names_in_lan_only() {
    let render = common::resolver_render();
    let lan = common::view_block(&render.text, "lan");
    let overlay = common::view_block(&render.text, "overlay");
    assert!(lan.contains("local-data: \"apphost.lan.example. 300 IN A 198.51.100.157\""));
    assert!(lan.contains("local-data: \"webhost.lan.example. 300 IN A 198.51.100.212\""));
    assert!(!overlay.contains("lan.example"));
    assert!(render.text.matches(".lan.example.").count() > 2);
}

// ported: render_dns.py tests/test_render_dns.py::test_lan_ptr_uses_the_lan_identity
#[test]
fn lan_ptr_uses_the_lan_identity() {
    let mut laptop = common::hosts().get(3).cloned().expect("the laptop");
    laptop.scopes.insert(
        "lan".to_owned(),
        Scope {
            publish: true,
            ptr: Some("laptop.lan.example.".to_owned()),
        },
    );
    let render = render_one(
        &common::resolver_deployment(),
        &common::profile(),
        laptop,
        Vec::new(),
    );
    let lan = common::view_block(&render.text, "lan");
    assert!(lan.contains("local-data-ptr: \"198.51.100.173 laptop.lan.example\""));
}

// ported: render_dns.py tests/test_render_dns.py::test_home_arpa_zone_is_only_emitted_where_used
#[test]
fn the_lan_zone_is_only_emitted_where_used() {
    let render = common::resolver_render();
    assert!(
        common::view_block(&render.text, "lan").contains("local-zone: \"lan.example.\" static")
    );
    assert!(
        !common::view_block(&render.text, "overlay")
            .contains("local-zone: \"lan.example.\" static")
    );
    // A declared zone no emitted name sits under is declared nowhere.
    assert!(!render.text.contains("tenant.example"));
}

// ported: render_dns.py tests/test_render_dns.py::test_lan_view_has_no_overlay_names
#[test]
fn the_lan_view_has_no_overlay_names() {
    let render = common::resolver_render();
    let lan = common::view_block(&render.text, "lan");
    assert!(
        !common::local_data(lan)
            .iter()
            .any(|record| record.contains(".overlay.example")),
        "the LAN view serves no overlay name"
    );
    assert!(lan.contains("local-zone: \"lan.example.\" static"));
    assert!(!lan.contains("local-zone: \"overlay.example.\" static"));
}

// ported: render_dns.py tests/test_render_dns.py::test_lan_aliases_use_the_consumer_root
#[test]
fn lan_aliases_use_the_lan_root() {
    let render = common::resolver_render();
    let lan = common::view_block(&render.text, "lan");
    for name in [
        "code", "identity", "console", "secrets", "workflow", "social", "media",
    ] {
        assert!(
            lan.contains(&format!("local-data: \"{name}.lan.example.")),
            "{name} is not served under the LAN root"
        );
    }
}

// ported: render_dns.py tests/test_render_dns.py::test_overlay_view_has_no_consumer_names
#[test]
fn the_overlay_view_has_no_lan_names() {
    let render = common::resolver_render();
    let overlay = common::view_block(&render.text, "overlay");
    assert!(!overlay.contains("lan.example"));
    assert!(overlay.contains("local-data: \"code.overlay.example."));
}

// ported: render_dns.py tests/test_render_dns.py::test_records_validate_against_the_schema
//
// The schema check itself belongs to the caller that parses a record: a record arrives here as a
// struct, so every field the reference's schema required is a field that has to be present to build
// one, and the renderer reads each of them.
#[test]
fn a_host_record_carries_every_field_the_reference_validated() {
    let host = HostRecord {
        id: "host:every-field".to_owned(),
        fqdn: "every-field.overlay.example.".to_owned(),
        lan_name: Some("everyfield.lan.example.".to_owned()),
        zone: "overlay.example.".to_owned(),
        addresses: BTreeMap::from([
            ("overlay".to_owned(), "192.0.2.9".to_owned()),
            ("lan".to_owned(), "198.51.100.9".to_owned()),
        ]),
        scopes: BTreeMap::from([
            (
                "overlay".to_owned(),
                Scope {
                    publish: true,
                    ptr: Some("every-field.overlay.example.".to_owned()),
                },
            ),
            (
                "lan".to_owned(),
                Scope {
                    publish: true,
                    ptr: Some("every-field.overlay.example.".to_owned()),
                },
            ),
        ]),
    };
    let render = render_one(
        &common::resolver_deployment(),
        &common::profile(),
        host,
        Vec::new(),
    );
    // Every field reaches the output: both names, both addresses, both reverse records.
    assert!(
        render
            .text
            .contains("every-field.overlay.example. 300 IN A 192.0.2.9")
    );
    assert!(
        render
            .text
            .contains("everyfield.lan.example. 300 IN A 198.51.100.9")
    );
    assert!(
        render
            .text
            .contains("local-data-ptr: \"192.0.2.9 every-field.overlay.example\"")
    );
    assert!(
        render
            .text
            .contains("local-data-ptr: \"198.51.100.9 every-field.overlay.example\"")
    );
}

// ported: render_dns.py tests/test_render_dns.py::test_copied_template_is_rejected
//
// The reference's template fails its schema until its placeholders are replaced. Here a record that
// still carries a placeholder is refused by the name check, which is the same refusal one layer in.
#[test]
fn a_record_with_a_placeholder_name_is_refused() {
    let template = host("host:placeholder", "<name>.overlay.example.", "192.0.2.9");
    let refused = dns::render(
        &common::resolver_deployment(),
        &common::profile(),
        &[template],
        &[],
    )
    .expect_err("a placeholder is not a name");
    assert_eq!(refused.code(), "invalid-name");
}

// ported: render_dns.py tests/test_render_dns.py::test_an_fqdn_alias_in_its_own_zone_declares_that_zone
#[test]
fn an_fqdn_alias_in_its_own_zone_declares_that_zone() {
    let mut host = common::hosts().get(3).cloned().expect("the laptop");
    host.lan_name = Some("laptop.lan.example.".to_owned());
    let mut deployment = common::resolver_deployment();
    deployment.local_zones = vec!["overlay.example.".to_owned(), "tenant.example.".to_owned()];
    let aliases = vec![AliasGroup {
        host: host.id.clone(),
        aliases: vec![Alias {
            name: "site.tenant.example.".to_owned(),
            fqdn: true,
            scopes: vec!["lan".to_owned()],
        }],
    }];
    let render = render_one(&deployment, &common::profile(), host, aliases);
    let data = common::local_data(&render.text);
    assert!(data.contains(&"site.tenant.example. 300 IN A 198.51.100.173".to_owned()));
    assert!(
        render
            .text
            .contains("local-zone: \"tenant.example.\" static")
    );
}

// The gotcha, not the reference: a record field that carries a quote, a space, a line break or a
// comment character is refused rather than interpolated into a directive.
#[test]
fn a_field_that_would_end_its_directive_is_refused() {
    let deployment = common::resolver_deployment();
    let profile = common::profile();
    for (fqdn, code) in [
        (
            "host\" 300 IN A 192.0.2.9\n  access-control: 0.0.0.0/0 allow.overlay.example.",
            "unsafe-field",
        ),
        ("host name.overlay.example.", "unsafe-field"),
        ("host#comment.overlay.example.", "unsafe-field"),
        ("host.overlay.example.\r", "unsafe-field"),
    ] {
        let refused = dns::render(
            &deployment,
            &profile,
            &[host("host:x", fqdn, "192.0.2.9")],
            &[],
        )
        .expect_err("an unsafe name");
        assert_eq!(refused.code(), code, "{fqdn:?}");
    }

    let mut deployment = common::resolver_deployment();
    deployment.views = vec!["over\"lay".to_owned()];
    let refused = dns::render(&deployment, &profile, &common::hosts(), &[]).expect_err("a view");
    assert_eq!(refused.code(), "unsafe-field");

    let mut host = host("host:address", "a.overlay.example.", "192.0.2.1");
    host.addresses
        .insert("overlay".to_owned(), "192.0.2.1 ; drop".to_owned());
    let refused =
        dns::render(&deployment_with_one_view(), &profile, &[host], &[]).expect_err("an address");
    assert_eq!(refused.code(), "invalid-address");
}

fn deployment_with_one_view() -> DnsDeployment {
    DnsDeployment {
        server: ServerWiring {
            interfaces: vec!["192.0.2.8".to_owned()],
            port: None,
            verbosity: None,
            access_control: Vec::new(),
        },
        local_zones: vec!["overlay.example.".to_owned()],
        views: vec!["overlay".to_owned()],
        default_ttl: None,
        forwarders: Vec::new(),
    }
}

// The gotcha, not the reference: two names for one address are one name; one name for two addresses
// is a collision the renderer refuses.
#[test]
fn a_name_that_would_resolve_to_two_addresses_is_refused() {
    let mut first = host("host:first", "first.overlay.example.", "192.0.2.1");
    first.fqdn = "shared.overlay.example.".to_owned();
    let mut second = host("host:second", "second.overlay.example.", "192.0.2.2");
    second.fqdn = "shared.overlay.example.".to_owned();
    let refused = dns::render(
        &deployment_with_one_view(),
        &common::profile(),
        &[first, second],
        &[],
    )
    .expect_err("one name, two addresses");
    assert_eq!(refused.code(), "name-collision");
    assert!(refused.to_string().contains("192.0.2.1"));
}

#[test]
fn a_duplicate_host_id_is_refused() {
    let refused = dns::render(
        &deployment_with_one_view(),
        &common::profile(),
        &[
            host("host:same", "a.overlay.example.", "192.0.2.1"),
            host("host:same", "b.overlay.example.", "192.0.2.2"),
        ],
        &[],
    )
    .expect_err("a duplicate id");
    assert_eq!(refused.code(), "duplicate-host-id");
}

#[test]
fn an_alias_equal_to_another_hosts_name_is_refused() {
    let refused = dns::render(
        &deployment_with_one_view(),
        &common::profile(),
        &[
            host("host:a", "taken.overlay.example.", "192.0.2.1"),
            host("host:b", "b.overlay.example.", "192.0.2.2"),
        ],
        &[AliasGroup {
            host: "host:b".to_owned(),
            aliases: vec![Alias {
                name: "taken".to_owned(),
                fqdn: false,
                scopes: Vec::new(),
            }],
        }],
    )
    .expect_err("an alias for another host's name");
    assert_eq!(refused.code(), "name-collision");
}

#[test]
fn an_alias_group_for_no_host_record_is_a_finding_not_a_silent_drop() {
    let render = dns::render(
        &deployment_with_one_view(),
        &common::profile(),
        &[host("host:a", "a.overlay.example.", "192.0.2.1")],
        &[AliasGroup {
            host: "host:missing".to_owned(),
            aliases: vec![Alias {
                name: "ghost".to_owned(),
                fqdn: false,
                scopes: Vec::new(),
            }],
        }],
    )
    .expect("a finding, not a refusal");
    assert_eq!(render.findings.len(), 1);
    assert_eq!(
        render.findings.first().map(|finding| finding.code),
        Some("alias-unknown-host")
    );
    assert!(!render.text.contains("ghost"));
}

#[test]
fn one_name_emitted_twice_for_one_address_is_a_finding() {
    let render = dns::render(
        &deployment_with_one_view(),
        &common::profile(),
        &[host("host:a", "a.overlay.example.", "192.0.2.1")],
        &[AliasGroup {
            host: "host:a".to_owned(),
            aliases: vec![
                Alias {
                    name: "a.overlay.example.".to_owned(),
                    fqdn: true,
                    scopes: Vec::new(),
                },
                Alias {
                    name: "a.overlay.example.".to_owned(),
                    fqdn: true,
                    scopes: Vec::new(),
                },
            ],
        }],
    )
    .expect("a finding");
    assert_eq!(
        render.findings.first().map(|finding| finding.code),
        Some("duplicate-name")
    );
    assert_eq!(common::local_data(&render.text).len(), 1);
}

#[test]
fn two_alias_groups_for_one_host_are_refused() {
    let group = AliasGroup {
        host: "host:a".to_owned(),
        aliases: vec![Alias {
            name: "one".to_owned(),
            fqdn: false,
            scopes: Vec::new(),
        }],
    };
    let refused = dns::render(
        &deployment_with_one_view(),
        &common::profile(),
        &[host("host:a", "a.overlay.example.", "192.0.2.1")],
        &[group.clone(), group],
    )
    .expect_err("two groups, one host");
    assert_eq!(refused.code(), "duplicate-alias-group");
}

// The gotcha, not the reference: a zone is compared on label boundaries, so a short zone does not
// claim a name whose text happens to end with it.
#[test]
fn a_zone_is_matched_on_labels_not_on_text_endings() {
    let mut deployment = deployment_with_one_view();
    deployment.local_zones = vec!["e.test.".to_owned()];
    let render = dns::render(
        &deployment,
        &common::profile(),
        &[host("host:a", "a.example.test.", "192.0.2.1")],
        &[],
    )
    .expect("a render");
    assert!(!render.text.contains("local-zone"), "{}", render.text);

    deployment.local_zones = vec!["example.test.".to_owned()];
    let render = dns::render(
        &deployment,
        &common::profile(),
        &[host("host:a", "a.example.test.", "192.0.2.1")],
        &[],
    )
    .expect("a render");
    assert!(render.text.contains("local-zone: \"example.test.\" static"));
}

// The gotcha, not the reference: a LAN name with no dot has no zone to lend an alias.
#[test]
fn a_lan_name_without_a_zone_is_refused() {
    let mut deployment = deployment_with_one_view();
    deployment.views = vec!["lan".to_owned()];
    let mut laptop = host("host:a", "a.overlay.example.", "192.0.2.1");
    laptop.lan_name = Some("nodot".to_owned());
    laptop
        .addresses
        .insert("lan".to_owned(), "198.51.100.1".to_owned());
    laptop.scopes.insert(
        "lan".to_owned(),
        Scope {
            publish: true,
            ptr: None,
        },
    );
    let refused = dns::render(&deployment, &common::profile(), &[laptop], &[])
        .expect_err("a LAN name without a zone");
    assert_eq!(refused.code(), "lan-name-without-zone");
}

// The gotcha, not the reference: an address that publishes in a view it has no address for is
// refused, and an address family decides the record type.
#[test]
fn an_address_family_decides_the_record_type_and_a_missing_one_is_refused() {
    let mut v6 = host("host:v6", "v6.overlay.example.", "2001:db8::1");
    v6.scopes.insert(
        "overlay".to_owned(),
        Scope {
            publish: true,
            ptr: Some("v6.overlay.example.".to_owned()),
        },
    );
    let render = dns::render(&deployment_with_one_view(), &common::profile(), &[v6], &[])
        .expect("an IPv6 host");
    assert!(
        render
            .text
            .contains("v6.overlay.example. 300 IN AAAA 2001:db8::1")
    );

    let mut missing = host("host:m", "m.overlay.example.", "192.0.2.5");
    missing.addresses.clear();
    let refused = dns::render(
        &deployment_with_one_view(),
        &common::profile(),
        &[missing],
        &[],
    )
    .expect_err("a host with no address");
    assert_eq!(refused.code(), "missing-address");

    let mut scoped = host("host:s", "s.overlay.example.", "fe80::1%eth0");
    scoped
        .addresses
        .insert("overlay".to_owned(), "fe80::1%eth0".to_owned());
    let refused = dns::render(
        &deployment_with_one_view(),
        &common::profile(),
        &[scoped],
        &[],
    )
    .expect_err("a scoped address");
    assert_eq!(refused.code(), "scoped-address");
}

#[test]
fn addresses_are_ordered_numerically_then_by_id_and_families_do_not_interleave() {
    let mut hosts = vec![
        host("host:b", "b.overlay.example.", "192.0.2.10"),
        host("host:a", "a.overlay.example.", "192.0.2.9"),
        host("host:v6", "v6.overlay.example.", "2001:db8::1"),
        host("host:z", "z.overlay.example.", "192.0.2.9"),
    ];
    for host in &mut hosts {
        host.scopes.insert(
            "overlay".to_owned(),
            Scope {
                publish: true,
                ptr: None,
            },
        );
    }
    let render = dns::render(&deployment_with_one_view(), &common::profile(), &hosts, &[])
        .expect("a render");
    let data = common::local_data(&render.text);
    assert_eq!(
        data,
        [
            "a.overlay.example. 300 IN A 192.0.2.9",
            "z.overlay.example. 300 IN A 192.0.2.9",
            "b.overlay.example. 300 IN A 192.0.2.10",
            "v6.overlay.example. 300 IN AAAA 2001:db8::1",
        ]
    );
}

// The gotcha, not the reference: the LAN rule is profile data, not the literal name `lan`.
#[test]
fn a_view_is_lan_style_only_when_the_profile_says_so() {
    let mut deployment = deployment_with_one_view();
    deployment.views = vec!["LAN".to_owned()];
    let mut laptop = host("host:a", "a.overlay.example.", "192.0.2.1");
    laptop.lan_name = Some("laptop.lan.example.".to_owned());
    laptop
        .addresses
        .insert("LAN".to_owned(), "198.51.100.1".to_owned());
    laptop.scopes.insert(
        "LAN".to_owned(),
        Scope {
            publish: true,
            ptr: None,
        },
    );

    // Not a LAN-style view by the default profile: it serves the overlay name.
    let render = dns::render(&deployment, &common::profile(), &[laptop.clone()], &[])
        .expect("an overlay view called LAN");
    assert!(
        render
            .text
            .contains("a.overlay.example. 300 IN A 198.51.100.1")
    );

    // Declared as LAN-style, it serves the LAN name and skips a host without one.
    let mut profile = common::profile();
    profile.dns.lan_views = vec!["LAN".to_owned()];
    let render = dns::render(&deployment, &profile, &[laptop], &[]).expect("a LAN view called LAN");
    assert!(
        render
            .text
            .contains("laptop.lan.example. 300 IN A 198.51.100.1")
    );

    let mut nameless = host("host:b", "b.overlay.example.", "192.0.2.2");
    nameless
        .addresses
        .insert("LAN".to_owned(), "198.51.100.2".to_owned());
    nameless.scopes.insert(
        "LAN".to_owned(),
        Scope {
            publish: true,
            ptr: None,
        },
    );
    let render = dns::render(&deployment, &profile, &[nameless], &[]).expect("a skipped host");
    assert!(!render.text.contains("local-data:"));
}

// The gotcha, not the reference: a numeric field is typed, so a negative or impossible value cannot
// be rendered at all.
#[test]
fn a_ttl_and_a_port_are_typed_and_non_negative() {
    assert_eq!(
        Ttl::parse(-1).expect_err("a negative TTL").code(),
        "negative-number"
    );
    assert_eq!(
        Port::parse(0).expect_err("a zero port").code(),
        "out-of-range"
    );
    assert_eq!(
        Port::parse(-53).expect_err("a negative port").code(),
        "negative-number"
    );

    let mut deployment = deployment_with_one_view();
    deployment.default_ttl = Some(Ttl::of(60));
    let render = dns::render(
        &deployment,
        &common::profile(),
        &[host("host:a", "a.overlay.example.", "192.0.2.1")],
        &[],
    )
    .expect("a render");
    assert!(render.text.contains("a.overlay.example. 60 IN A 192.0.2.1"));
}

#[test]
fn the_deployment_supplies_verbosity_port_and_access_order() {
    let mut deployment = deployment_with_one_view();
    deployment.server.port = Some(Port::of(5353));
    deployment.server.verbosity = Some(2);
    deployment.server.access_control = vec![
        AccessRule {
            network: "192.0.2.0/24".to_owned(),
            action: AccessAction::Allow,
            view: None,
        },
        AccessRule {
            network: "0.0.0.0/0".to_owned(),
            action: AccessAction::Refuse,
            view: None,
        },
    ];
    let render = dns::render(
        &deployment,
        &common::profile(),
        &[host("host:a", "a.overlay.example.", "192.0.2.1")],
        &[],
    )
    .expect("a render");
    let lines: Vec<&str> = render.text.lines().collect();
    assert!(lines.contains(&"  verbosity: 2"));
    assert!(lines.contains(&"  port: 5353"));
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.contains("access-control:"))
            .copied()
            .collect::<Vec<_>>(),
        [
            "  access-control: 192.0.2.0/24 allow",
            "  access-control: 0.0.0.0/0 refuse"
        ]
    );
}

#[test]
fn a_deployment_without_interfaces_or_views_is_refused() {
    let mut deployment = deployment_with_one_view();
    deployment.server.interfaces.clear();
    assert_eq!(
        dns::render(&deployment, &common::profile(), &[], &[])
            .expect_err("no interfaces")
            .code(),
        "missing-field"
    );
    let mut deployment = deployment_with_one_view();
    deployment.views.clear();
    assert_eq!(
        dns::render(&deployment, &common::profile(), &[], &[])
            .expect_err("no views")
            .code(),
        "missing-field"
    );
}

// The collision check is judged on the DNS name, not on the spelling it was declared with. A DNS
// name is case-insensitive, so two hosts differing only by ASCII letter case are one name; letting
// both publish would put two records for that name in the view, pointing at different addresses,
// with neither a refusal nor a finding. Compare the emitted text as written and that is what
// happens.
#[test]
fn a_name_that_differs_only_by_letter_case_is_a_collision() {
    let deployment = deployment_with_one_view();
    let refused = dns::render(
        &deployment,
        &common::profile(),
        &[
            host("host:one", "Gateway.overlay.example.", "192.0.2.4"),
            host("host:two", "gateway.overlay.example.", "192.0.2.5"),
        ],
        &[],
    )
    .expect_err("one name, two addresses");
    assert_eq!(refused.code(), "name-collision");
}

// A trailing root dot is notation rather than part of the name, so `gateway.overlay.example.` and
// `gateway.overlay.example` are the same name and the same collision.
#[test]
fn a_name_that_differs_only_by_a_trailing_dot_is_a_collision() {
    let deployment = deployment_with_one_view();
    let refused = dns::render(
        &deployment,
        &common::profile(),
        &[
            host("host:one", "gateway.overlay.example.", "192.0.2.4"),
            host("host:two", "gateway.overlay.example", "192.0.2.5"),
        ],
        &[],
    )
    .expect_err("one name, two addresses");
    assert_eq!(refused.code(), "name-collision");
}

// The same name twice with the same address is not a collision: the view would answer one address
// either way, so it is reported rather than refused.
#[test]
fn the_same_name_and_address_twice_is_reported_not_refused() {
    let deployment = deployment_with_one_view();
    let rendered = dns::render(
        &deployment,
        &common::profile(),
        &[
            host("host:one", "Gateway.overlay.example.", "192.0.2.4"),
            host("host:two", "gateway.overlay.example", "192.0.2.4"),
        ],
        &[],
    )
    .expect("one name, one address");
    assert!(
        rendered
            .findings
            .iter()
            .any(|finding| finding.code == "duplicate-name")
    );
}

// A quote in the chroot or the working directory would end the quoted value early, leaving the rest
// of it outside the quotes as configuration of its own.
#[test]
fn a_quote_in_the_chroot_or_the_directory_is_refused() {
    for (chroot, directory) in [
        ("/etc/\"resolver\"", "/etc/resolver"),
        ("/etc/resolver", "/etc/\"resolver"),
    ] {
        let mut profile = common::profile();
        profile.dns.chroot = chroot.to_owned();
        profile.dns.directory = directory.to_owned();
        let refused = dns::render(
            &deployment_with_one_view(),
            &profile,
            &[host("host:one", "gateway.overlay.example.", "192.0.2.4")],
            &[],
        )
        .expect_err("a quote ends the value");
        assert_eq!(refused.code(), "unsafe-field", "{chroot} / {directory}");
    }
}
