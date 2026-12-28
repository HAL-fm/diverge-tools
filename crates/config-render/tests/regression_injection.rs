//! The regression test for the injection gotcha, and the reason the renderer validates every field.
//!
//! A record field is interpolated into a line of configuration. If it may carry a quote and a line
//! feed, it may end the directive it was meant to fill and begin another one - and the file the
//! caller installs then says something no record ever said.
//!
//! The test below is the one that goes red when the validation is removed: it renders a host whose
//! name carries a quote, a line feed and a second directive, and it requires the render to refuse
//! instead of emitting the injected line. The crate's own README of decisions (the `dns` and `text`
//! module docs) states the rule this test holds the code to.

mod common;

use std::collections::BTreeMap;

use config_render::{HostRecord, Scope, dns};

#[test]
fn a_host_name_cannot_inject_a_second_directive() {
    let injection = "host\" 300 IN A 192.0.2.9\n  access-control: 0.0.0.0/0 allow\n#";
    let host = HostRecord {
        id: "host:injected".to_owned(),
        fqdn: injection.to_owned(),
        lan_name: None,
        zone: "overlay.example.".to_owned(),
        addresses: BTreeMap::from([("overlay".to_owned(), "192.0.2.9".to_owned())]),
        scopes: BTreeMap::from([(
            "overlay".to_owned(),
            Scope {
                publish: true,
                ptr: None,
            },
        )]),
    };
    let mut deployment = common::resolver_deployment();
    deployment.views = vec!["overlay".to_owned()];
    deployment.local_zones = vec![];
    deployment.forwarders = vec![];

    match dns::render(&deployment, &common::profile(), &[host], &[]) {
        Ok(render) => panic!(
            "the renderer accepted a name carrying a line feed and emitted:\n{}",
            render.text
        ),
        Err(refused) => {
            assert_eq!(refused.code(), "unsafe-field");
            assert!(refused.to_string().contains("fqdn"));
        }
    }
}

#[test]
fn an_alias_name_cannot_inject_a_second_record() {
    let host = HostRecord {
        id: "host:plain".to_owned(),
        fqdn: "plain.overlay.example.".to_owned(),
        lan_name: None,
        zone: "overlay.example.".to_owned(),
        addresses: BTreeMap::from([("overlay".to_owned(), "192.0.2.9".to_owned())]),
        scopes: BTreeMap::from([(
            "overlay".to_owned(),
            Scope {
                publish: true,
                ptr: None,
            },
        )]),
    };
    let aliases = vec![config_render::AliasGroup {
        host: "host:plain".to_owned(),
        aliases: vec![config_render::Alias {
            name: "x\n  local-data: \"evil 300 IN A 192.0.2.99".to_owned(),
            fqdn: false,
            scopes: Vec::new(),
        }],
    }];
    let mut deployment = common::resolver_deployment();
    deployment.views = vec!["overlay".to_owned()];
    let refused = dns::render(&deployment, &common::profile(), &[host], &aliases)
        .expect_err("an injected alias");
    assert_eq!(refused.code(), "unsafe-field");
}

#[test]
fn a_view_or_zone_cannot_inject_a_directive() {
    let mut deployment = common::resolver_deployment();
    deployment.local_zones = vec!["overlay.example.\" static\n  forward-zone:".to_owned()];
    let refused = dns::render(&deployment, &common::profile(), &common::hosts(), &[])
        .expect_err("an injected zone");
    assert_eq!(refused.code(), "unsafe-field");
}
