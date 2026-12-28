//! The identity-plane renderer, ported from the reference's renderer tests.
//!
//! No network, no system change. Citations name the reference's script as `render_identity.py`,
//! which is its file with the product name replaced by a neutral one; the test function names that
//! carried the product name are renamed the same way.

mod common;

use config_render::{
    AgentRecord, IdentityDeployment, PlaneEntry, Profile, PurposeRecord, TransportKey, identity,
};

fn render(
    agents: &[AgentRecord],
    purposes: &[PurposeRecord],
) -> Result<config_render::IdentityRender, config_render::Error> {
    identity::render(
        &common::identity_deployment(),
        &common::profile(),
        agents,
        purposes,
    )
}

fn purposes_for(agents: &[AgentRecord]) -> Vec<PurposeRecord> {
    agents
        .iter()
        .map(|agent| common::purpose(&agent.name))
        .collect()
}

// ported: render_identity.py tests/test_render_identity.py::test_well_known_and_dns_are_rendered_from_the_join
#[test]
fn well_known_and_dns_are_rendered_from_the_join() {
    let agents = [common::agent("alpha", common::PUBLIC_ALPHA)];
    let render = render(&agents, &purposes_for(&agents)).expect("a render");
    let document = config_render::json::parse(&render.well_known).expect("json");
    let map = document.as_map().expect("a mapping");
    assert_eq!(
        map.get("relay").and_then(|value| value.as_str()),
        Some(common::RELAY)
    );
    assert_eq!(
        map.get("community_id").and_then(|value| value.as_str()),
        Some(common::COMMUNITY)
    );
    let identity = map
        .get("identities")
        .and_then(|value| value.as_map())
        .and_then(|identities| identities.get("alpha"))
        .and_then(|value| value.as_map())
        .expect("the identity");
    assert_eq!(
        identity.get("key").and_then(|value| value.as_str()),
        Some(common::PUBLIC_ALPHA)
    );
    assert_eq!(
        identity.get("purpose").and_then(|value| value.as_str()),
        Some("alpha does a thing.")
    );
    assert_eq!(
        identity.get("subject").and_then(|value| value.as_str()),
        Some("agent:alpha")
    );

    assert!(
        render
            .zone
            .contains("_identity._tcp.example.test. 300 IN SRV 0 5 443 relay.example.test.")
    );
    assert!(
        render
            .zone
            .contains(&format!("key={}", common::PUBLIC_ALPHA_B64))
    );
}

// ported: render_identity.py tests/test_render_identity.py::test_rendering_is_deterministic_and_ordered_by_name
#[test]
fn rendering_is_deterministic_and_ordered_by_name() {
    let agents = [
        common::agent("sparky", common::PUBLIC_BETA),
        common::agent("alpha", common::PUBLIC_ALPHA),
    ];
    let purposes = purposes_for(&agents);
    let first = render(&agents, &purposes).expect("a render");
    let mut reversed = agents.to_vec();
    reversed.reverse();
    let second = render(&reversed, &purposes).expect("a render");
    assert_eq!(
        first
            .entries
            .iter()
            .map(|entry| entry.name.clone())
            .collect::<Vec<_>>(),
        ["alpha", "sparky"]
    );
    assert_eq!(first.well_known, second.well_known);
    assert_eq!(first.zone, second.zone);
}

// ported: render_identity.py tests/test_render_identity.py::test_an_agent_without_a_plane_key_is_not_on_the_plane
#[test]
fn an_agent_without_a_plane_key_is_not_on_the_plane() {
    let mut agent = common::agent("silent", common::PUBLIC_ALPHA);
    agent.transport_keys.clear();
    let render = render(&[agent], &[]).expect("a render");
    assert!(render.entries.is_empty());
    assert!(!render.well_known.contains("silent"));
    assert!(!render.zone.contains("silent"));
}

// ported: render_identity.py tests/test_render_identity.py::test_a_published_agent_without_a_purpose_is_an_error
#[test]
fn a_published_agent_without_a_purpose_is_an_error() {
    let agents = [common::agent("alpha", common::PUBLIC_ALPHA)];
    let refused = render(&agents, &[]).expect_err("no purpose");
    assert_eq!(refused.code(), "missing-purpose");
}

// ported: render_identity.py tests/test_render_identity.py::test_an_observer_of_the_plane_cannot_be_published_as_a_speaker
#[test]
fn an_observer_of_the_plane_cannot_be_published_as_a_speaker() {
    let agents = [common::agent("alpha", common::PUBLIC_ALPHA)];
    let mut purpose = common::purpose("alpha");
    purpose.planes = vec![PlaneEntry {
        plane: "identity".to_owned(),
        role: "observes".to_owned(),
    }];
    let refused = render(&agents, &[purpose]).expect_err("a non-speaking role");
    assert_eq!(refused.code(), "wrong-role");
}

// ported: render_identity.py tests/test_render_identity.py::test_a_non_hex_public_key_is_rejected
#[test]
fn a_non_hex_public_key_is_rejected() {
    let agents = [common::agent("alpha", "not-a-key")];
    let refused = render(&agents, &purposes_for(&agents)).expect_err("a bad key");
    assert_eq!(refused.code(), "invalid-public-key");
}

// ported: render_identity.py tests/test_render_identity.py::test_a_relay_that_disagrees_with_the_deployment_is_rejected
#[test]
fn a_relay_that_disagrees_with_the_deployment_is_rejected() {
    let mut agent = common::agent("alpha", common::PUBLIC_ALPHA);
    if let Some(key) = agent.transport_keys.first_mut() {
        key.relay = "wss://elsewhere.example.test".to_owned();
    }
    let refused = render(
        &[agent],
        &purposes_for(&[common::agent("alpha", common::PUBLIC_ALPHA)]),
    )
    .expect_err("a foreign relay");
    assert_eq!(refused.code(), "relay-mismatch");
}

// ported: render_identity.py tests/test_render_identity.py::test_duplicate_names_are_rejected
#[test]
fn duplicate_names_are_rejected() {
    let agents = [
        common::agent("alpha", common::PUBLIC_ALPHA),
        common::agent("alpha", common::PUBLIC_BETA),
    ];
    let refused = render(&agents, &[common::purpose("alpha")]).expect_err("a duplicate name");
    assert_eq!(refused.code(), "duplicate-agent-id");
}

// ported: render_identity.py tests/test_render_identity.py::test_the_real_records_render
//
// The reference read a sibling checkout's records; this port renders the fixture and pins what the
// reference produced for it (the SRV line and the two base64 keys).
#[test]
fn the_records_render() {
    let (agents, purposes) = common::agents_and_purposes();
    let deployment = common::identity_deployment();
    let render =
        identity::render(&deployment, &common::profile(), &agents, &purposes).expect("a render");
    assert_eq!(
        render
            .entries
            .iter()
            .map(|entry| entry.name.clone())
            .collect::<Vec<_>>(),
        ["alpha", "beta"]
    );
    assert!(
        render
            .zone
            .contains("_identity._tcp.example.test. 300 IN SRV 0 5 443 relay.example.test.")
    );
    assert!(render.zone.contains(&format!(
        "alpha._identity.example.test. 300 IN TXT \"v=v1; relay=relay.example.test; community={}; key={}\"",
        common::COMMUNITY,
        common::PUBLIC_ALPHA_B64
    )));
    assert!(render.zone.contains(&format!(
        "beta._identity.example.test. 300 IN TXT \"v=v1; relay=relay.example.test; community={}; key={}\"",
        common::COMMUNITY,
        common::PUBLIC_BETA_B64
    )));
}

// The gotcha, not the reference: a key is normalised to lowercase at render, so one key has one text
// in the document, in the TXT record and in the resolver's answer.
#[test]
fn a_key_is_normalised_to_lowercase() {
    let agents = [common::agent("alpha", &common::PUBLIC_ALPHA.to_uppercase())];
    let render = render(&agents, &purposes_for(&agents)).expect("a render");
    assert!(render.well_known.contains(common::PUBLIC_ALPHA));
    assert!(
        !render
            .well_known
            .contains(&common::PUBLIC_ALPHA.to_uppercase())
    );
    assert!(
        render
            .zone
            .contains(&format!("key={}", common::PUBLIC_ALPHA_B64))
    );
    assert_eq!(
        render.entries.first().map(|entry| entry.key_hex.as_str()),
        Some(common::PUBLIC_ALPHA)
    );
}

// The gotcha, not the reference: an identity name that is not one label cannot be read back out of a
// DNS owner, so it is refused.
#[test]
fn a_dotted_identity_name_is_refused() {
    let agents = [common::agent("a.b", common::PUBLIC_ALPHA)];
    let refused = render(&agents, &purposes_for(&agents)).expect_err("a dotted name");
    assert_eq!(refused.code(), "invalid-identity-name");
}

// The gotcha, not the reference: a name that would leave its directive is refused before it is
// written, and a community that would add a TXT field is refused too.
#[test]
fn an_identity_field_that_would_leave_its_slot_is_refused() {
    let agents = [common::agent("alpha", common::PUBLIC_ALPHA)];
    let mut purpose = common::purpose("alpha");
    purpose.purpose = Some("   ".to_owned());
    let refused = render(&agents, &[purpose]).expect_err("blank purpose");
    assert_eq!(refused.code(), "blank-purpose");

    let mut purpose = common::purpose("alpha");
    purpose.purpose = Some("  alpha\n\tdoes   a thing. ".to_owned());
    let render = render(&agents, &[purpose]).expect("a render");
    assert_eq!(
        render.entries.first().map(|entry| entry.purpose.as_str()),
        Some("alpha does a thing.")
    );

    // A community the record and the deployment agree on, which would still add a TXT field.
    let mut deployment = common::identity_deployment();
    deployment.community_id = Some("a;key=b".to_owned());
    let mut agent = common::agent("alpha", common::PUBLIC_ALPHA);
    if let Some(key) = agent.transport_keys.first_mut() {
        key.community = Some("a;key=b".to_owned());
    }
    let refused = identity::render(
        &deployment,
        &common::profile(),
        &[agent],
        &[common::purpose("alpha")],
    )
    .expect_err("a community that adds a field");
    assert_eq!(refused.code(), "unsafe-field");
}

#[test]
fn more_than_one_plane_key_is_refused() {
    let mut agent = common::agent("alpha", common::PUBLIC_ALPHA);
    agent.transport_keys.push(TransportKey {
        transport: "identity".to_owned(),
        relay: common::RELAY.to_owned(),
        community: Some(common::COMMUNITY.to_owned()),
        public_key: common::PUBLIC_BETA.to_owned(),
    });
    let refused = render(&[agent], &[common::purpose("alpha")]).expect_err("two keys");
    assert_eq!(refused.code(), "multiple-transport-keys");
}

#[test]
fn a_community_that_disagrees_with_the_deployment_is_refused() {
    let mut agent = common::agent("alpha", common::PUBLIC_ALPHA);
    if let Some(key) = agent.transport_keys.first_mut() {
        key.community = Some("another-community".to_owned());
    }
    let refused = render(&[agent], &[common::purpose("alpha")]).expect_err("a foreign community");
    assert_eq!(refused.code(), "community-mismatch");
}

#[test]
fn a_purpose_with_no_plane_entry_is_refused() {
    let agents = [common::agent("alpha", common::PUBLIC_ALPHA)];
    let mut purpose = common::purpose("alpha");
    purpose.planes = vec![PlaneEntry {
        plane: "other".to_owned(),
        role: "speaks".to_owned(),
    }];
    let refused = render(&agents, &[purpose]).expect_err("no plane entry");
    assert_eq!(refused.code(), "no-plane-entry");
}

#[test]
fn a_duplicate_purpose_or_one_without_a_subject_is_refused() {
    let agents = [common::agent("alpha", common::PUBLIC_ALPHA)];
    let purpose = common::purpose("alpha");
    let refused = render(&agents, &[purpose.clone(), purpose]).expect_err("a duplicate purpose");
    assert_eq!(refused.code(), "duplicate-purpose");

    let mut anonymous = common::purpose("alpha");
    anonymous.subject = None;
    let refused = render(&agents, &[anonymous]).expect_err("no subject");
    assert_eq!(refused.code(), "purpose-without-subject");
}

#[test]
fn a_deployment_without_a_relay_or_a_zone_is_refused() {
    let mut deployment = IdentityDeployment {
        relay_url: String::new(),
        ..common::identity_deployment()
    };
    assert_eq!(
        identity::render(&deployment, &common::profile(), &[], &[])
            .expect_err("no relay")
            .code(),
        "missing-field"
    );
    deployment = IdentityDeployment {
        dns_zone: String::new(),
        ..common::identity_deployment()
    };
    assert_eq!(
        identity::render(&deployment, &common::profile(), &[], &[])
            .expect_err("no zone")
            .code(),
        "missing-field"
    );
}

#[test]
fn the_profiles_plane_and_role_are_data() {
    let mut agents = [common::agent("alpha", common::PUBLIC_ALPHA)];
    if let Some(key) = agents
        .first_mut()
        .and_then(|agent| agent.transport_keys.first_mut())
    {
        key.transport = "other-plane".to_owned();
    }
    let mut purpose = common::purpose("alpha");
    purpose.planes = vec![PlaneEntry {
        plane: "other-plane".to_owned(),
        role: "announces".to_owned(),
    }];
    let mut profile = Profile::default();
    profile.identity.plane = "other-plane".to_owned();
    profile.identity.speaking_role = "announces".to_owned();
    let render = identity::render(
        &common::identity_deployment(),
        &profile,
        &agents,
        &[purpose],
    )
    .expect("the profile names the plane and the role");
    assert_eq!(render.entries.len(), 1);
}

#[test]
fn a_deployment_without_a_community_omits_it_from_the_txt_record() {
    let agents = [common::agent("alpha", common::PUBLIC_ALPHA)];
    let deployment = IdentityDeployment {
        community_id: None,
        ..common::identity_deployment()
    };
    let render = identity::render(
        &deployment,
        &common::profile(),
        &agents,
        &[common::purpose("alpha")],
    )
    .expect("a render");
    assert!(!render.zone.contains("community="));
    assert!(render.well_known.contains("\"community_id\": null"));
}
