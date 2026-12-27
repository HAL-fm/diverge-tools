//! The policy's grant, and the three switches it is made of.
//!
//! A policy grants an action when three independent statements are all true: the gate has
//! authority, remediation is enabled, and a target action is named. The policy also declares the
//! two bounds the measured side is judged against - the hourly action cap and the cooldown window.
//! It declares nothing about what has happened; that arrives as a [`Reading`](crate::Reading).

use std::fmt;

/// How the gate is being run for a tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Enforcing: the gate's verdict is one of the conditions an action has to meet.
    Enforce,
    /// A shadow period: the gate is evaluated and records what it would have said, and grants
    /// nothing. A shadow period that could change an outcome would not be a shadow period.
    Shadow,
}

impl Mode {
    /// The mode's name, as a policy declares it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Enforce => "enforce",
            Self::Shadow => "shadow",
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Which of the policy grant's three statements was not true.
///
/// The order of these is the order [`Policy::withheld`] answers them in, and it is the order of the
/// grant's own strata: authority is whether the gate may speak at all, remediation is whether the
/// action is one the policy runs, and the target action is what the action is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Withheld {
    /// The gate has no authority: it is not enabled, it is shadowed, or its mode is not enforce.
    AuthorityNotGranted,
    /// Remediation is not enabled by the policy.
    RemediationDisabled,
    /// The policy names no target action, so there is no action to unlock.
    NoTargetAction,
}

impl Withheld {
    /// A stable code for this cause.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::AuthorityNotGranted => "authority_not_granted",
            Self::RemediationDisabled => "remediation_disabled",
            Self::NoTargetAction => "no_target_action",
        }
    }
}

impl fmt::Display for Withheld {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AuthorityNotGranted => {
                "the gate has no authority to grant it: it is not enabled, it is in shadow, or its \
                 mode is not enforce"
            }
            Self::RemediationDisabled => "remediation is not enabled by the policy",
            Self::NoTargetAction => "the policy names no target action",
        })
    }
}

/// What a tenant's policy grants, and the two bounds it declares.
///
/// Built by [`Policy::enforcing`] and then narrowed: nothing here is defaulted on the caller's
/// behalf. In particular a policy that declares no hourly cap does *not* get one, and does not get
/// an unlimited one either - it is refused, because a cap the policy never named is not a cap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    authority: bool,
    mode: Mode,
    shadow: bool,
    remediation: bool,
    target_action: Option<String>,
    max_actions_per_hour: Option<u64>,
    cooldown_seconds: Option<u64>,
}

impl Policy {
    /// An enforcing policy that grants remediation for `target_action`.
    ///
    /// The gate has authority (enabled, enforce mode, no shadow flag) and remediation is enabled.
    /// Neither bound is declared: [`with_max_actions_per_hour`](Self::with_max_actions_per_hour)
    /// and [`with_cooldown_seconds`](Self::with_cooldown_seconds) are the caller's to state, and
    /// the two defaults are deliberately different - no cap refuses every action, while no cooldown
    /// window means no cooldown is in force.
    #[must_use]
    pub fn enforcing(target_action: impl Into<String>) -> Self {
        Self {
            authority: true,
            mode: Mode::Enforce,
            shadow: false,
            remediation: true,
            target_action: Some(target_action.into()),
            max_actions_per_hour: None,
            cooldown_seconds: None,
        }
    }

    /// An enforcing policy in a shadow period: the gate is evaluated and grants nothing.
    #[must_use]
    pub fn shadowed(target_action: impl Into<String>) -> Self {
        Self::enforcing(target_action).with_shadow(true)
    }

    /// Set whether the gate is enabled at all.
    #[must_use]
    pub fn with_authority(mut self, enabled: bool) -> Self {
        self.authority = enabled;
        self
    }

    /// Set how the gate is being run.
    #[must_use]
    pub fn with_mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    /// Set the shadow flag. A shadowed policy grants nothing whatever its mode says.
    #[must_use]
    pub fn with_shadow(mut self, shadow: bool) -> Self {
        self.shadow = shadow;
        self
    }

    /// Set whether the policy runs remediation at all.
    #[must_use]
    pub fn with_remediation(mut self, enabled: bool) -> Self {
        self.remediation = enabled;
        self
    }

    /// Declare the hourly cap the measured count is judged against.
    #[must_use]
    pub fn with_max_actions_per_hour(mut self, cap: u64) -> Self {
        self.max_actions_per_hour = Some(cap);
        self
    }

    /// Declare a cooldown window, in seconds, after an action before another may fire.
    #[must_use]
    pub fn with_cooldown_seconds(mut self, window: u64) -> Self {
        self.cooldown_seconds = Some(window);
        self
    }

    /// Whether the gate is enabled, before the mode and shadow flag are read.
    #[must_use]
    pub const fn authority_enabled(&self) -> bool {
        self.authority
    }

    /// How the gate is being run.
    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.mode
    }

    /// Whether a shadow period is declared.
    #[must_use]
    pub const fn shadow(&self) -> bool {
        self.shadow
    }

    /// Whether the policy runs remediation at all.
    #[must_use]
    pub const fn remediation_enabled(&self) -> bool {
        self.remediation
    }

    /// The target action as the policy spells it, or `None` when it names none.
    ///
    /// Spelled, not normalised: a whitespace-only action is an action the policy named, and stays
    /// one here.
    #[must_use]
    pub fn target_action(&self) -> Option<&str> {
        self.target_action.as_deref()
    }

    /// The hourly cap, or `None` when the policy declares none.
    #[must_use]
    pub const fn max_actions_per_hour(&self) -> Option<u64> {
        self.max_actions_per_hour
    }

    /// The cooldown window in seconds, or `None` when no cooldown is declared.
    #[must_use]
    pub const fn cooldown_seconds(&self) -> Option<u64> {
        self.cooldown_seconds
    }

    /// Whether the policy grants the gate authority: enabled, enforcing, and not in shadow.
    ///
    /// All three are required. A shadow flag with enforce mode is a shadow period, and a mode that
    /// is not enforce is one however the flag is set.
    #[must_use]
    pub const fn authority_granted(&self) -> bool {
        self.authority && !self.shadow && matches!(self.mode, Mode::Enforce)
    }

    /// The action the gate's verdict is judged against: the target action, or `none`.
    ///
    /// A policy that names no action, or names the empty string, is judged against `none`, exactly
    /// as the reference did - so a verdict that itself says `none` can satisfy the gate condition
    /// while the grant still withholds. The policy condition is checked first, so the answer is
    /// still the policy's; only the recorded explanation differs.
    #[must_use]
    pub fn judged_action(&self) -> &str {
        match self.target_action() {
            Some(action) if !action.is_empty() => action,
            _ => "none",
        }
    }

    /// The action the policy grants, or `None` when it grants none.
    ///
    /// `none` is not an action: a policy that names it, names nothing, or names the empty string
    /// grants nothing.
    #[must_use]
    pub fn granted_action(&self) -> Option<&str> {
        match self.judged_action() {
            "none" => None,
            action => Some(action),
        }
    }

    /// The first statement of the grant that is not true, in the grant's own order.
    #[must_use]
    pub fn withheld(&self) -> Option<Withheld> {
        if !self.authority_granted() {
            Some(Withheld::AuthorityNotGranted)
        } else if !self.remediation {
            Some(Withheld::RemediationDisabled)
        } else if self.granted_action().is_none() {
            Some(Withheld::NoTargetAction)
        } else {
            None
        }
    }
}
