//! Determinism: the same records render the same bytes whatever order they arrive in, and a rendered
//! surface is always in sync with itself.
//!
//! The reference sorted hosts by address inside a view, so its output was already order-independent
//! for hosts; its aliases, its identities and its document keys were not all. This crate states the
//! rule for every collection that reaches the output and proves it here over permutations rather than
//! over one order.

mod common;

use std::collections::BTreeMap;

use config_render::{
    Attempt, IdentityLive, Profile, Value, Verdict, dns, dns_drift, identity, identity_drift,
    proxy, proxy_drift,
};

fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    match items.len() {
        0 | 1 => vec![items.to_vec()],
        _ => {
            let mut out = Vec::new();
            for index in 0..items.len() {
                let mut rest = items.to_vec();
                let head = rest.remove(index);
                for mut tail in permutations(&rest) {
                    let mut one = vec![head.clone()];
                    one.append(&mut tail);
                    out.push(one);
                }
            }
            out
        }
    }
}

#[test]
fn the_resolver_render_does_not_depend_on_the_order_of_the_hosts() {
    let deployment = common::resolver_deployment();
    let profile = Profile::default();
    let aliases = common::aliases();
    let hosts = common::hosts();
    let first = dns::render(&deployment, &profile, &hosts, &aliases).expect("a render");
    for order in permutations(&hosts) {
        let render = dns::render(&deployment, &profile, &order, &aliases).expect("a render");
        assert_eq!(render.text, first.text);
        assert_eq!(render.findings, first.findings);
    }
}

#[test]
fn the_resolver_render_does_not_depend_on_the_order_of_the_alias_groups() {
    let deployment = common::resolver_deployment();
    let profile = Profile::default();
    let hosts = common::hosts();
    let aliases = common::aliases();
    let first = dns::render(&deployment, &profile, &hosts, &aliases).expect("a render");
    for order in permutations(&aliases) {
        let render = dns::render(&deployment, &profile, &hosts, &order).expect("a render");
        assert_eq!(render.text, first.text);
    }
}

#[test]
fn the_identity_render_does_not_depend_on_the_order_of_the_agents() {
    let (agents, purposes) = common::agents_and_purposes();
    let deployment = common::identity_deployment();
    let profile = Profile::default();
    let first = identity::render(&deployment, &profile, &agents, &purposes).expect("a render");
    for order in permutations(&agents) {
        let render = identity::render(&deployment, &profile, &order, &purposes).expect("a render");
        assert_eq!(render.well_known, first.well_known);
        assert_eq!(render.zone, first.zone);
    }
    for order in permutations(&purposes) {
        let render = identity::render(&deployment, &profile, &agents, &order).expect("a render");
        assert_eq!(render.well_known, first.well_known);
    }
}

#[test]
fn a_rendered_resolver_configuration_is_in_sync_with_itself() {
    let render = common::resolver_render();
    assert_eq!(
        dns_drift(&render.text, &render.text).verdict(),
        Verdict::InSync
    );
}

#[test]
fn a_rendered_identity_surface_is_in_sync_with_itself() {
    let render = common::identity_render();
    let live = IdentityLive {
        well_known: Attempt::Read(render.well_known.clone()),
        dns: Attempt::Read(
            config_render::rendered_dns_snapshot(
                &render.zone,
                &common::profile(),
                &common::identity_deployment(),
            )
            .expect("a snapshot"),
        ),
    };
    let report = identity_drift(
        &render,
        &common::profile(),
        &common::identity_deployment(),
        &live,
    );
    assert_eq!(report.verdict(), Verdict::InSync);
}

#[test]
fn a_rendered_proxy_tree_is_in_sync_with_itself() {
    for (deployment, ingress) in [
        (common::proxy_deployment(), common::platform_ingress()),
        (common::proxy_deployment(), common::path_ingress()),
        (common::merged_deployment(), common::edge_ingress()),
    ] {
        let render = proxy::render(
            &deployment,
            &common::profile(),
            &common::purpose_with(ingress),
        )
        .expect("a render");
        let live: BTreeMap<String, Value> = render
            .files
            .iter()
            .map(|file| (file.path.clone(), file.document.clone()))
            .collect();
        assert_eq!(proxy_drift(&render, &live).verdict(), Verdict::InSync);
    }
}

#[test]
fn two_renders_of_one_proxy_purpose_are_identical() {
    let first = proxy::render(
        &common::merged_deployment(),
        &common::profile(),
        &common::purpose_with(common::edge_ingress()),
    )
    .expect("a render");
    let second = proxy::render(
        &common::merged_deployment(),
        &common::profile(),
        &common::purpose_with(common::edge_ingress()),
    )
    .expect("a render");
    assert_eq!(first.files, second.files);
    assert_eq!(
        proxy::dump_all(&first.files).expect("yaml"),
        proxy::dump_all(&second.files).expect("yaml")
    );
}
