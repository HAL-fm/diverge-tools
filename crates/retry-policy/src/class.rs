//! Operation classes: a per-attempt timeout and an attempt budget, resolved without rewriting the
//! policy the caller passed in.
//!
//! Site creation is an order of magnitude slower than reading metadata, and one global timeout
//! either truncates the slow call or stalls the fast ones, so a caller declares a class and the
//! policy resolves it. The same is true of attempts: a teardown would rather report a partial
//! result than hang.
//!
//! The reference's resolver assigned the class budget onto the policy it was handed and returned
//! that same object, so a policy first resolved for one class carried that class's budget into
//! every later resolution. [`OperationClass::resolve`] returns a new policy value and leaves its
//! input alone; there is no way to observe a class through a policy that has been through one.

use crate::error::Refusal;
use crate::policy::RetryPolicy;

/// A per-attempt timeout, in whole seconds.
///
/// The class table's budgets are whole seconds -- 10, 30, 600 and 120 -- so the type carries whole
/// seconds and a caller converts once at the seam where it hands the budget to a client. Carrying
/// whole seconds means no policy value in this crate can be an infinity or a `NaN`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timeout(u64);

impl Timeout {
    /// The timeout in seconds.
    #[must_use]
    pub const fn as_secs(self) -> u64 {
        self.0
    }
}

/// The class a caller picks when it has none to declare.
///
/// This is the reference's default class. It is not applied silently anywhere: a class the caller
/// names must be a declared one, and this constant is what a caller without one passes.
pub const DEFAULT_CLASS: OperationClass = OperationClass::Create;

/// The work an attempt is doing, which sets its timeout and its default attempt budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OperationClass {
    /// Cheap reads: list organizations, get a client, read metadata.
    Metadata,
    /// Writes that create one thing: add an organization, register a client.
    Create,
    /// Site creation: minutes rather than seconds.
    Provision,
    /// Teardown: fewer attempts, because a partial report beats a hang.
    Teardown,
}

impl OperationClass {
    /// The class named by `name`, exactly as written.
    ///
    /// Names are compared case-sensitively and without trimming, so `Metadata` and `metadata ` are
    /// both unknown. A default here would apply one class's budgets to another class's work, which
    /// is why the reference raised instead and why this is a refusal rather than an `Option` a
    /// caller can ignore with a default.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownClass`] naming whatever arrived.
    pub fn from_name(name: &str) -> Result<Self, Refusal> {
        match name {
            "metadata" => Ok(Self::Metadata),
            "create" => Ok(Self::Create),
            "provision" => Ok(Self::Provision),
            "teardown" => Ok(Self::Teardown),
            _ => Err(Refusal::UnknownClass {
                name: name.to_owned(),
            }),
        }
    }

    /// The class name, as [`OperationClass::from_name`] reads it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Metadata => "metadata",
            Self::Create => "create",
            Self::Provision => "provision",
            Self::Teardown => "teardown",
        }
    }

    /// The attempt budget this class allows.
    #[must_use]
    pub const fn max_attempts(self) -> u32 {
        match self {
            Self::Metadata => 4,
            Self::Create => 4,
            Self::Provision => 3,
            Self::Teardown => 2,
        }
    }

    /// The per-attempt timeout this class allows.
    #[must_use]
    pub const fn timeout(self) -> Timeout {
        match self {
            Self::Metadata => Timeout(10),
            Self::Create => Timeout(30),
            Self::Provision => Timeout(600),
            Self::Teardown => Timeout(120),
        }
    }

    /// A policy with the default delays and this class's attempt budget.
    #[must_use]
    pub fn policy(self) -> RetryPolicy {
        self.resolve(RetryPolicy::default()).policy()
    }

    /// This class's budget and timeout, beside a policy derived from `requested`.
    ///
    /// The attempt budget is the **minimum** of the caller's and the class's, never the class's
    /// outright: the class is a default, and a caller who tightened the budget must not have it
    /// silently widened back. `requested` is returned unchanged in every field it keeps, and the
    /// value handed in is not touched at all.
    #[must_use]
    pub fn resolve(self, requested: RetryPolicy) -> ClassPolicy {
        let max_attempts = if requested.max_attempts() < self.max_attempts() {
            requested.max_attempts()
        } else {
            self.max_attempts()
        };
        ClassPolicy {
            policy: requested.with_validated_max_attempts(max_attempts),
            timeout: self.timeout(),
        }
    }
}

/// A class resolved into the policy in force and the timeout to use per attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassPolicy {
    policy: RetryPolicy,
    timeout: Timeout,
}

impl ClassPolicy {
    /// The policy to decide with.
    #[must_use]
    pub const fn policy(&self) -> RetryPolicy {
        self.policy
    }

    /// The timeout to hand to the client for each attempt.
    #[must_use]
    pub const fn timeout(&self) -> Timeout {
        self.timeout
    }
}
