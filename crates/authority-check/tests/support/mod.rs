//! A small fixed world for the ported cases: one authorised participant, one suspended, one bare, one
//! stranger, and an attestation that resolves to a builder.
//!
//! Nothing here reaches outside the process. The instant is pinned, the registry is in memory, the
//! attestation is a constant, and the commission table is empty unless a case fills it -- which is what lets
//! the same cases run on both gate targets under qemu.
#![allow(dead_code)]

use authority_check::{
    AttributeMatch, Conditions, Gate, GrantRules, InMemoryAttestation, InMemoryCommissions,
    InMemoryRegistry, Instant, Judgement, Participant, Refusal, Request, ResolutionRules, Rule,
    Signals, Standing, StaticJudgement, Verdict,
};

/// The instant every case is evaluated at.
pub const NOW: i64 = 1_800_000_000;

/// The procedure the authorised participant may run.
pub const PROCEDURE: &str = "repos:write";

/// The participant that holds a grant covering [`PROCEDURE`].
pub const BUILDER: &str = "participant:builder";
/// A participant that exists and is suspended.
pub const PAUSED: &str = "participant:paused";
/// A participant that exists, is active, and holds nothing.
pub const BARE: &str = "participant:bare";
/// A participant id no registry in these cases knows.
pub const STRANGER: &str = "participant:stranger";

/// The floor a judgement has to reach to count as a confirmation.
pub const FLOOR: f32 = 0.7;

/// The pinned instant.
#[must_use]
pub fn now() -> Instant {
    Instant::from_seconds(NOW)
}

/// What the host attests in these cases.
#[must_use]
pub fn signals() -> Signals {
    Signals::new()
        .with_capability("host-root")
        .with_attribute("flow", "/jobs/nightly/build")
        .with_attribute("worker_group", "Builders")
        .with_attribute("permissioned_as", "service-account:builder")
}

/// One rule: a nightly build flow, run by the builders group, on a host with a root of trust.
#[must_use]
pub fn rules() -> ResolutionRules {
    let conditions = Conditions::any()
        .with_signal("flow", AttributeMatch::Basename("build".to_owned()))
        .with_signal(
            "worker_group",
            AttributeMatch::ExactIgnoreCase("builders".to_owned()),
        )
        .requiring(authority_check::CapabilityRequirement::One(
            "host-root".to_owned(),
        ));
    ResolutionRules::unique([Rule::new("builder-flow", "actor:builder").when(conditions)])
        .expect("the table is well formed")
}

/// The registry these cases start from.
#[must_use]
pub fn registry() -> InMemoryRegistry {
    InMemoryRegistry::new([
        Participant::active(BUILDER).with_grants([PROCEDURE]),
        Participant::active(PAUSED)
            .with_standing(Standing::Suspended)
            .with_grants([PROCEDURE]),
        Participant::active(BARE),
    ])
}

/// A world wired the way a test wants it.
pub struct World {
    /// The participant records.
    pub registry: InMemoryRegistry,
    /// What the host attests.
    pub attestation: InMemoryAttestation,
    /// How an actor is resolved.
    pub rules: ResolutionRules,
    /// The declared commissions.
    pub commissions: InMemoryCommissions,
    /// The grant keyword table.
    pub grants: GrantRules,
    /// What the model says, if anything.
    pub confirmer: StaticJudgement,
    /// The confidence a judgement needs to count.
    pub floor: f32,
}

/// The default world: one authorised builder, no commissions, nothing to confirm with.
#[must_use]
pub fn world() -> World {
    World {
        registry: registry(),
        attestation: InMemoryAttestation::new(signals()),
        rules: rules(),
        commissions: InMemoryCommissions::default(),
        grants: GrantRules::default(),
        confirmer: StaticJudgement::silent(),
        floor: FLOOR,
    }
}

impl World {
    /// Check a request at the pinned instant.
    pub fn check(&self, producer: &str, procedure: &str) -> Result<Verdict, Refusal> {
        self.check_at(producer, procedure, now())
    }

    /// Check a request at a chosen instant.
    pub fn check_at(
        &self,
        producer: &str,
        procedure: &str,
        at: Instant,
    ) -> Result<Verdict, Refusal> {
        Gate::new(&self.registry, &self.attestation, &self.rules)
            .with_commissions(&self.commissions)
            .with_confirmer(&self.confirmer)
            .with_confidence_floor(self.floor)
            .with_grant_rules(self.grants.clone())
            .check(&Request::new(producer, procedure, at))
    }

    /// The same world with this registry.
    #[must_use]
    pub fn with_registry(mut self, registry: InMemoryRegistry) -> Self {
        self.registry = registry;
        self
    }

    /// The same world with this attestation.
    #[must_use]
    pub fn with_attestation(mut self, attestation: InMemoryAttestation) -> Self {
        self.attestation = attestation;
        self
    }

    /// The same world with these resolution rules.
    #[must_use]
    pub fn with_rules(mut self, rules: ResolutionRules) -> Self {
        self.rules = rules;
        self
    }

    /// The same world with these commissions.
    #[must_use]
    pub fn with_commissions(mut self, commissions: InMemoryCommissions) -> Self {
        self.commissions = commissions;
        self
    }

    /// The same world with this grant table.
    #[must_use]
    pub fn with_grant_rules(mut self, grants: GrantRules) -> Self {
        self.grants = grants;
        self
    }

    /// The same world with a model that always says this.
    #[must_use]
    pub fn with_judgement(mut self, judgement: Judgement) -> Self {
        self.confirmer = StaticJudgement::new(judgement);
        self
    }
}
