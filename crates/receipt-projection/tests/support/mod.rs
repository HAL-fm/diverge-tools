//! Fixtures shared by the integration tests.
//!
//! The structure is the reference's, field for field: the projector's context reads a realm, a
//! mount and a source (`receipts.py` lines 67-84), the emitter's actor base and context extension
//! are `activities.py` lines 29-33, and the three activity shapes are lines 116-169. Every name is
//! neutral (`realm-a`, `tenants/a`, `fleet-a`, `host-01`) so a fixture says nothing about an
//! estate, and every instant is fixed so no test depends on a clock.

#![allow(dead_code)]

use receipt_projection::{
    ActivitySpec, Counts, Deployment, Failure, Map, Outcome, Profile, Projector, Receipt, Value,
};

/// A fixed instant, in the shape the reference's clock renders (`receipts.py` line 52).
pub const AT: &str = "2026-01-02T03:04:05.678Z";

/// A second fixed instant, for records that must differ in time alone.
pub const LATER: &str = "2026-01-02T04:05:06.789Z";

/// The tenant every outcome belongs to.
pub const TENANT: &str = "tenant-a";

/// The actor the reference's emitter publishes under (`activities.py` lines 33 and 80).
pub const ACTOR: &str = "https://actors.diverge.invalid/reconciler";

/// A subject reference, in the identifier shape of the neutral profile.
pub const SUBJECT_REF: &str = "urn:diverge:fleet:device:host-01";

/// A projector over the neutral profile and a deployment with three non-empty facts.
pub fn projector() -> Projector {
    Projector::new(
        Profile::neutral(),
        Deployment::new("realm-a", "tenants/a", "fleet-a"),
    )
    .expect("the neutral profile and a named deployment")
}

/// An empty JSON object, which is a payload with nothing in it.
pub fn empty() -> Value {
    Value::Object(Map::new())
}

/// An object with one key.
pub fn one(key: &str, value: Value) -> Value {
    Value::object([(key, value)])
}

/// An activity spec with an identifier, an instant and the standard subject reference.
pub fn spec(token: &str, published: &str) -> ActivitySpec {
    ActivitySpec::new(
        &Profile::neutral().activity_id(ACTOR, token),
        published,
        SUBJECT_REF,
    )
}

/// A successful apply with two subjects provisioned and three changes seen.
pub fn applied() -> Outcome {
    Outcome::applied(TENANT).with_counts(Counts {
        provisioned: 2,
        diff: 3,
        ..Counts::default()
    })
}

/// A failed apply in a named phase.
pub fn failed() -> Outcome {
    Outcome::failed(TENANT, Failure::new("boom").in_phase("PROVISIONING"))
}

/// A successful dry run.
pub fn planned() -> Outcome {
    Outcome::planned(TENANT)
}

/// The receipt the applied outcome produces, carried by the bus activity at `/a/1`.
pub fn receipt() -> Receipt {
    projector()
        .receipt(&applied(), AT, "reconciler-a", "https://bus.invalid/a/1")
        .expect("a receipt with an instant, an actor and a reference")
}
