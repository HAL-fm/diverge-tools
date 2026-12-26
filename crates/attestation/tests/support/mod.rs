//! Shared fixtures: the deployment's vocabulary and one activity.
//!
//! Compiled into each test binary, so an item used by only one of them looks dead to the others; the whole
//! module is test scaffolding and none of it ships.
#![allow(dead_code)]

use attestation::{
    Activity, ActivityType, ActorRule, AddressRule, Context, HmacSha256, Vocabulary,
};

pub const ACTIVITYSTREAMS: &str = "https://www.w3.org/ns/activitystreams";
pub const EXTENSION: &str = "urn:example:ext:";
pub const ID_PREFIX: &str = "urn:example:activity:";
pub const ARTIFACT: &str =
    "artifact://sha256/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub const ACTOR: &str = "example:agent:tars";
pub const PUBLISHED: &str = "2026-11-17T00:00:00Z";
pub const ACTIVITY_ID: &str = "urn:example:activity:00000000-0000-4000-8000-000000000000";
pub const TARGET: &str = "urn:example:collection:audit";

/// Zero entropy on purpose: the leak scan has nothing to find and the pattern still matches.
pub fn key() -> Vec<u8> {
    vec![b'k'; 32]
}

pub fn signer() -> HmacSha256 {
    HmacSha256::new(&key()).expect("a key with bytes in it")
}

pub fn vocabulary() -> Vocabulary {
    Vocabulary::new(
        Context::new(ACTIVITYSTREAMS, "ext", EXTENSION),
        ID_PREFIX,
        ActorRule::new("example", "agent"),
        AddressRule::new("artifact", "sha256"),
    )
}

pub fn activity() -> Activity {
    Activity::build(
        &vocabulary(),
        ACTOR,
        ARTIFACT,
        ActivityType::Create,
        ACTIVITY_ID,
        PUBLISHED,
    )
    .expect("an attestation")
}
