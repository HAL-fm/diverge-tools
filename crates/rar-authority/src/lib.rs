//! `rar-authority` — what a principal may do, computed from its grants rather than asserted.
//!
//! Port of the estate's authority core: scope bands and the no-escalation rule
//! (`users.py::_validate_roles`), the RFC 9396 authority bundle (`rar.py::compile`), the ACL decision
//! (`adapters/<store>.py::evaluate_rar_acl`) and per-platform entitlement scaling
//! (`platform_matrix.py::PlatformRarProfile.evaluate`).
//!
//! Four things live here, and each one is evaluated rather than trusted:
//!
//! * **Scope** — a total order of bands, parsed fail-closed;
//! * **Grants** — a participant may assign at most what it holds ([`check_grant`]);
//! * **Bundle** — held roles plus standing compile to a ceiling and an effective scope, with a
//!   vitality circuit-breaker;
//! * **Decision** — a path and a capability against a bundle, with the tenant rail, reflected custom
//!   roles, datatype coverage and the exhausted-read-only rule ([`AclRequest`]).
//!
//! # The must-fix this port carries, and its two ancestors
//!
//! The reference has two functions with the same name and opposite defaults for a band it does not
//! know:
//!
//! * `users.py::_scope_index` returns the **highest** index for an unknown band, with a comment that
//!   an unconfined grantor should not be silently demoted. That is the bug the audit found: a grantor
//!   holding a role the catalog has never heard of inherits *system* scope and can grant anything —
//!   `catalog.get(h, "")` misses, `_scope_index("")` answers 3, and the escalation check compares
//!   every requested role against the top band.
//! * `rar.py::scope_index` returns the **lowest** index for an unknown band — fail-safe in one
//!   direction and a silent demotion in the other.
//!
//! Neither is a rule this crate can carry. [`ScopeBand::parse`] refuses a band it does not know, and
//! [`check_grant`] refuses a grantor whose role does not resolve. An unknown grantor role denies the
//! grant; it never becomes a band. The negative tests for exactly this are in `tests/authority.rs`.
//!
//! # Role and scope names come from the naming profile
//!
//! [`Vocabulary::resolve`] classifies a name through [`naming_profile::Registry`] and checks the
//! [`naming_profile::Verdict`] directly, so the four outcomes it can reach stay distinct:
//!
//! * [`Resolution::Role`] — the profile accepted the name and the catalog knows the role;
//! * [`Resolution::Unknown`] — the profile accepted it but the catalog does not declare it;
//! * [`Resolution::NoRole`] — the profile matched the identifier but it names no role (a namespace
//!   declaration, or a prefix with no class);
//! * [`Resolution::Denied`] — the profile refused it, with the profile's own code.
//!
//! Collapsing those into "not a role" would lose the difference between a deployment misconfiguration
//! and an attack, which is the difference an operator has to act on.
//!
//! A **bare** role name (no `:`) skips the profile entirely and is looked up in the catalog by name.
//! That is deliberate — most deployments spell a role `operator`, not `diverge:role:operator` — but it
//! means the profile cannot refuse a typo in the bare form: an unknown name is
//! [`Resolution::Unknown`], not a profile denial.
//!
//! # What the decision does not carry, stated so nobody assumes it
//!
//! * **`datatypes/` is the path convention**, not a rule of this crate: a datatype-governed path is
//!   read as `<rail>/datatypes/<Datatype>/…`, and a path that follows neither that convention nor a
//!   custom role is refused rather than guessed at.
//! * **Attribute-driven privileges are not compiled into the bundle.** The reference derives some
//!   privileges from standing attributes; [`AuthorityBundle::privileges`] carries only what the held
//!   roles confer. An operator who relies on the attribute path gets fewer privileges here, not more —
//!   the failure is a refusal, never a widening.
//!
//! # Deliberate deviations from the Python reference
//!
//! * **Unknown band and unknown role fail closed**, as above, in both directions of the grant.
//! * **The grantor is explicit.** `grantor = None` in the reference means the platform acting as
//!   itself, holding every scope. Here that is [`Grantor::Platform`], spelled out, so a missing
//!   grantor is a type error rather than a privilege.
//! * **No JSON dependency.** Entitlements are [`Field`]s and decisions are types; the reference builds
//!   dicts because it has to serialise them for a CLI. A caller that wants JSON renders it.
//! * **The level gate's threshold table is data**, and the vitality threshold is a field, not a
//!   constant.
//! * **`build_scoped_urn` is not ported.** It composes a tenant URN from a topology this crate does
//!   not know; it belongs with whoever owns the identity layout.
//!
//! # Example
//!
//! ```
//! use rar_authority::{
//!     AuthorityError, Grantor, RoleCatalog, RoleEntry, ScopeBand, Vocabulary, check_grant,
//! };
//! use naming_profile::Registry;
//!
//! let mut catalog = RoleCatalog::new();
//! catalog.declare("member", RoleEntry::new(ScopeBand::Member, &[], &["read"]));
//! catalog.declare(
//!     "operator",
//!     RoleEntry::new(ScopeBand::Operator, &[], &["read", "restart"]),
//! );
//! catalog.declare(
//!     "custodian",
//!     RoleEntry::new(ScopeBand::Custodian, &[], &["read", "restart", "rebind"]),
//! );
//! let vocabulary = Vocabulary::new(catalog);
//! let registry = Registry::from_json("{}").expect("a registry with no prefixes");
//!
//! // A grantor may confer at most what it holds.
//! let held = vec!["operator".to_owned()];
//! let grant = check_grant(
//!     &vocabulary,
//!     &registry,
//!     Grantor::Roles(&held),
//!     &["operator".to_owned()],
//! )
//! .expect("a grant inside the grantor's band");
//! assert_eq!(grant.band, ScopeBand::Operator);
//!
//! // A custodian role is above an operator, so the same grantor cannot confer it.
//! let refused = check_grant(
//!     &vocabulary,
//!     &registry,
//!     Grantor::Roles(&held),
//!     &["custodian".to_owned()],
//! )
//! .expect_err("an escalation is refused");
//! assert!(matches!(refused, AuthorityError::Escalation { .. }));
//!
//! // A band this build does not know is not a band.
//! assert!(ScopeBand::parse("superuser").is_err());
//! ```

use naming_profile::{Registry, Verdict};
use std::collections::{BTreeMap, BTreeSet};

/// The bands of authority, lowest to highest. The order is the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScopeBand {
    /// Reaches its own record and reads the shared surface.
    Member,
    /// Reaches operational surface.
    Operator,
    /// Reaches configuration and custody.
    Custodian,
    /// Reaches everything; reserved for the platform acting as itself.
    System,
}

impl ScopeBand {
    /// Every band, lowest first.
    pub const ALL: [Self; 4] = [Self::Member, Self::Operator, Self::Custodian, Self::System];

    /// The band's ordinal.
    #[must_use]
    pub fn index(self) -> u8 {
        match self {
            Self::Member => 0,
            Self::Operator => 1,
            Self::Custodian => 2,
            Self::System => 3,
        }
    }

    /// The band's contract spelling.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Member => "member",
            Self::Operator => "operator",
            Self::Custodian => "custodian",
            Self::System => "system",
        }
    }

    /// The band a name denotes, or a refusal.
    ///
    /// # Errors
    /// [`AuthorityError::UnknownBand`] — a band this build does not know is not a band. Answering
    /// `Member` would silently demote an operator; answering `System` would silently promote one.
    pub fn parse(name: &str) -> Result<Self, AuthorityError> {
        let lowered = name.trim().to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|band| band.as_str() == lowered)
            .ok_or_else(|| AuthorityError::UnknownBand(name.to_owned()))
    }

    /// The band reached by holding a set of bands: the highest.
    #[must_use]
    pub fn highest(bands: impl IntoIterator<Item = Self>) -> Self {
        bands.into_iter().max().unwrap_or(Self::Member)
    }
}

/// Whether a principal is in good standing with its standing source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vitality {
    /// Standing is current and not exhausted.
    Healthy,
    /// Standing is exhausted: the circuit-breaker drops the principal to `member` and read-only.
    Exhausted,
    /// No standing source is attached, so no gate can be applied by it.
    Untethered,
}

impl Vitality {
    /// The contract spelling.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Exhausted => "exhausted",
            Self::Untethered => "untethered",
        }
    }
}

/// A refusal from the authority layer. Every variant is a deny, and they are kept apart because an
/// operator acts differently on a misconfiguration than on an attack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorityError {
    /// A scope band this build does not know.
    UnknownBand(String),
    /// The naming profile refused the name outright.
    Denied {
        /// A name that does not resolve.
        name: String,
        /// The profile's own refusal code.
        code: &'static str,
        /// The profile's explanation.
        detail: String,
    },
    /// The profile accepted the name, but it names no role.
    NoRole {
        /// A name that resolves to something other than a role.
        name: String,
        /// Why it is not a role.
        detail: String,
    },
    /// The profile accepted the name and the catalog does not declare it.
    UnknownRole(String),
    /// A grantor role that does not resolve. The grant is refused, never widened.
    UnknownGrantorRole(String),
    /// A role whose band exceeds the grantor's.
    Escalation {
        /// The role the grant asked for.
        role: String,
        /// Its band.
        band: ScopeBand,
        /// The grantor's highest band.
        grantor: ScopeBand,
    },
}

impl std::fmt::Display for AuthorityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownBand(name) => write!(f, "unknown scope band {name:?}"),
            Self::Denied { name, code, detail } => {
                write!(
                    f,
                    "name {name:?} refused by the naming profile ({code}): {detail}"
                )
            }
            Self::NoRole { name, detail } => write!(f, "name {name:?} names no role: {detail}"),
            Self::UnknownRole(name) => write!(f, "role {name:?} is not declared by this catalog"),
            Self::UnknownGrantorRole(name) => write!(
                f,
                "grantor role {name:?} does not resolve, so the grantor's scope is unknown and the \
                 grant is refused (no privilege escalation)"
            ),
            Self::Escalation {
                role,
                band,
                grantor,
            } => write!(
                f,
                "role {role:?} is {band:?} scope and the grantor holds {grantor:?}: a participant \
                 may assign at most what they hold"
            ),
        }
    }
}

impl std::error::Error for AuthorityError {}

/// What a role carries when a principal holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleEntry {
    /// The band the role confers.
    pub band: ScopeBand,
    /// The datatypes the role authorises, e.g. `User`, `Portal`.
    pub datatypes: Vec<String>,
    /// The privileges the role confers beyond the always-present `read`.
    pub privileges: Vec<String>,
    /// The domain the role belongs to.
    pub domain: String,
    /// The standing attribute that governs it.
    pub attribute: String,
}

impl RoleEntry {
    /// A role in one band with the given datatypes and privileges.
    #[must_use]
    pub fn new(band: ScopeBand, datatypes: &[&str], privileges: &[&str]) -> Self {
        Self {
            band,
            datatypes: datatypes.iter().map(|d| (*d).to_owned()).collect(),
            privileges: privileges.iter().map(|p| (*p).to_owned()).collect(),
            domain: "general".to_owned(),
            attribute: "con".to_owned(),
        }
    }
}

/// The roles a deployment declares. Data, not a constant: one operator's catalog is not another's.
#[derive(Debug, Clone, Default)]
pub struct RoleCatalog {
    roles: BTreeMap<String, RoleEntry>,
}

impl RoleCatalog {
    /// An empty catalog.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Declare a role.
    pub fn declare(&mut self, name: &str, entry: RoleEntry) {
        self.roles.insert(name.to_owned(), entry);
    }

    /// The role, when declared.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&RoleEntry> {
        self.roles.get(name)
    }

    /// Every declared role name.
    #[must_use]
    pub fn names(&self) -> BTreeSet<&str> {
        self.roles.keys().map(String::as_str).collect()
    }
}

/// What a name resolved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution<'a> {
    /// The profile accepted the name and the catalog declares the role.
    Role {
        /// The role name as the catalog spells it.
        name: &'a str,
        /// The role.
        entry: &'a RoleEntry,
    },
    /// The profile accepted the name; the catalog does not declare it.
    Unknown(String),
    /// The profile matched the identifier, but it names no role.
    NoRole {
        /// The name.
        name: String,
        /// Why it is not a role.
        detail: String,
    },
    /// The profile refused the name.
    Denied {
        /// The name.
        name: String,
        /// The profile's refusal code.
        code: &'static str,
        /// The profile's explanation.
        detail: String,
    },
}

impl Resolution<'_> {
    /// The band, when this is a declared role.
    #[must_use]
    pub fn band(&self) -> Option<ScopeBand> {
        match self {
            Self::Role { entry, .. } => Some(entry.band),
            _ => None,
        }
    }

    /// The role name, when this is a declared role.
    #[must_use]
    pub fn role_name(&self) -> Option<&str> {
        match self {
            Self::Role { name, .. } => Some(name),
            _ => None,
        }
    }

    /// Turn a non-role resolution into the refusal it is.
    fn into_error(self, grantor: bool) -> AuthorityError {
        match self {
            Self::Role { .. } => unreachable!("a resolved role is not a refusal"),
            Self::Unknown(name) => {
                if grantor {
                    AuthorityError::UnknownGrantorRole(name)
                } else {
                    AuthorityError::UnknownRole(name)
                }
            }
            Self::NoRole { name, detail } => AuthorityError::NoRole { name, detail },
            Self::Denied { name, code, detail } => AuthorityError::Denied { name, code, detail },
        }
    }
}

/// The declared roles, resolved against a naming profile.
#[derive(Debug, Clone, Default)]
pub struct Vocabulary {
    catalog: RoleCatalog,
}

impl Vocabulary {
    /// Build from a catalog.
    #[must_use]
    pub fn new(catalog: RoleCatalog) -> Self {
        Self { catalog }
    }

    /// The catalog.
    #[must_use]
    pub fn catalog(&self) -> &RoleCatalog {
        &self.catalog
    }

    /// The catalog's entry for a name, borrowed from the catalog so the resolution carries the
    /// catalog's own spelling rather than one the caller typed.
    fn lookup(&self, candidate: &str) -> Resolution<'_> {
        match self.catalog.roles.get_key_value(candidate) {
            Some((name, entry)) => Resolution::Role {
                name: name.as_str(),
                entry,
            },
            None => Resolution::Unknown(candidate.to_owned()),
        }
    }

    /// Resolve a role or scope name.
    ///
    /// A name that carries a `:` is treated as an identifier and classified by the profile; a bare
    /// name is looked up in the catalog directly. The `Verdict` is inspected rather than reduced to
    /// "did anything match", so a refusal and a missing role stay distinguishable.
    #[must_use]
    pub fn resolve<'a>(&'a self, registry: &Registry, name: &str) -> Resolution<'a> {
        if !name.contains(':') {
            return self.lookup(name);
        }
        match registry.classify(name) {
            Verdict::Denied { code, detail } => Resolution::Denied {
                name: name.to_owned(),
                code,
                detail,
            },
            Verdict::Info { code, detail } => Resolution::NoRole {
                name: name.to_owned(),
                detail: format!("the naming profile reports {code}: {detail}"),
            },
            Verdict::Ok { role, .. } => match role {
                Some(role) => self.lookup(&role),
                None => Resolution::NoRole {
                    name: name.to_owned(),
                    detail: "the naming profile matched the identifier but names no role"
                        .to_owned(),
                },
            },
        }
    }
}

/// Who is granting.
#[derive(Debug, Clone, Copy)]
pub enum Grantor<'a> {
    /// The platform acting as itself: it holds every band, and this is a deliberate statement rather
    /// than an absent argument.
    Platform,
    /// A participant holding these roles.
    Roles(&'a [String]),
}

/// What a grant was allowed to confer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// The granted roles, as the catalog spells them.
    pub roles: Vec<String>,
    /// The highest band conferred.
    pub band: ScopeBand,
}

/// Apply the two gates: the roles must be declared, and they must not exceed the grantor's scope.
///
/// # Errors
/// Any role that does not resolve (unknown, denied, or not a role) is a refusal, and so is any grant
/// beyond the grantor's band. An unresolvable *grantor* role is the sharp case: its scope is unknown,
/// so the grant is refused rather than computed against a guessed band.
pub fn check_grant(
    vocabulary: &Vocabulary,
    registry: &Registry,
    grantor: Grantor<'_>,
    granted: &[String],
) -> Result<Grant, AuthorityError> {
    let grantor_band = match grantor {
        Grantor::Platform => ScopeBand::System,
        Grantor::Roles(held) => {
            let mut bands = Vec::with_capacity(held.len());
            for role in held {
                match vocabulary.resolve(registry, role) {
                    Resolution::Role { entry, .. } => bands.push(entry.band),
                    other => return Err(other.into_error(true)),
                }
            }
            // Holding nothing is member scope, which may still grant a member role and nothing above.
            ScopeBand::highest(bands)
        }
    };

    let mut granted_roles = Vec::with_capacity(granted.len());
    let mut bands = Vec::with_capacity(granted.len());
    for role in granted {
        match vocabulary.resolve(registry, role) {
            Resolution::Role { name, entry } => {
                if entry.band > grantor_band {
                    return Err(AuthorityError::Escalation {
                        role: name.to_owned(),
                        band: entry.band,
                        grantor: grantor_band,
                    });
                }
                granted_roles.push(name.to_owned());
                bands.push(entry.band);
            }
            other => return Err(other.into_error(false)),
        }
    }
    Ok(Grant {
        roles: granted_roles,
        band: ScopeBand::highest(bands),
    })
}

/// What a standing source reports about a principal.
#[derive(Debug, Clone, PartialEq)]
pub struct Standing {
    /// Whether the principal has a standing source attached.
    pub tethered: bool,
    /// The level the source reports.
    pub level: u32,
    /// Hit points: the vitality signal.
    pub hp: f64,
    /// The attributes the source reports (`str`, `int`, `con`, `per`).
    pub attributes: BTreeMap<String, i64>,
    /// The class the source reports.
    pub class: String,
}

impl Default for Standing {
    fn default() -> Self {
        Self {
            tethered: true,
            level: 1,
            hp: 50.0,
            attributes: BTreeMap::new(),
            class: "warrior".to_owned(),
        }
    }
}

impl Standing {
    /// The value of one attribute, or zero.
    #[must_use]
    pub fn attribute(&self, name: &str) -> i64 {
        self.attributes.get(name).copied().unwrap_or(0)
    }
}

/// A compiled authority bundle: what a principal holds, after the ceiling, the level gate and the
/// vitality circuit-breaker have had their say.
#[derive(Debug, Clone, PartialEq)]
pub struct AuthorityBundle {
    /// Who the bundle is about.
    pub subject: String,
    /// The full scope the grants confer.
    pub scope_ceiling: ScopeBand,
    /// The scope that is actually usable.
    pub effective_scope: ScopeBand,
    /// The principal's vitality.
    pub vitality: Vitality,
    /// The roles held at the effective scope.
    pub roles: Vec<String>,
    /// The datatypes those roles authorise.
    pub datatypes: BTreeSet<String>,
    /// The privileges those roles confer, always including `read`.
    pub privileges: BTreeSet<String>,
    /// The standing the bundle was compiled from, when one existed.
    pub standing: Option<Standing>,
}

/// How a deployment gates bands on standing.
#[derive(Debug, Clone)]
pub struct LevelThresholds {
    /// The minimum level that unlocks each band.
    pub minimum_level: BTreeMap<ScopeBand, u32>,
    /// At or below this many hit points, the principal is exhausted.
    pub critical_hp: f64,
}

impl Default for LevelThresholds {
    fn default() -> Self {
        let mut minimum_level = BTreeMap::new();
        minimum_level.insert(ScopeBand::Member, 1);
        minimum_level.insert(ScopeBand::Operator, 5);
        minimum_level.insert(ScopeBand::Custodian, 15);
        minimum_level.insert(ScopeBand::System, 1);
        Self {
            minimum_level,
            critical_hp: 30.0,
        }
    }
}

/// What to compile.
#[derive(Debug, Clone)]
pub struct CompileRequest {
    /// The principal being compiled.
    pub subject: String,
    /// The roles its system of record declares.
    pub roles: Vec<String>,
    /// Its standing, when a standing source is attached.
    pub standing: Option<Standing>,
    /// Whether the level gate applies. A platform principal's standing is not a tenant's to gate.
    pub enforce_level_gate: bool,
}

/// Compile a bundle.
///
/// # Errors
/// A role that does not resolve is a refusal, never a default band.
pub fn compile(
    vocabulary: &Vocabulary,
    registry: &Registry,
    thresholds: &LevelThresholds,
    request: &CompileRequest,
) -> Result<AuthorityBundle, AuthorityError> {
    let mut bands = Vec::with_capacity(request.roles.len());
    let mut names = Vec::with_capacity(request.roles.len());
    for role in &request.roles {
        match vocabulary.resolve(registry, role) {
            Resolution::Role { name, entry } => {
                names.push(name.to_owned());
                bands.push(entry.band);
            }
            other => return Err(other.into_error(false)),
        }
    }
    // No roles is member scope, not an error: a principal may exist before it is granted anything.
    let scope_ceiling = if request.roles.is_empty() {
        ScopeBand::Member
    } else {
        ScopeBand::highest(bands)
    };

    let standing = request.standing.clone().unwrap_or_default();
    let tethered = request.standing.as_ref().is_some_and(|s| s.tethered);
    let (effective_scope, vitality) = if !tethered {
        let scope = if request.enforce_level_gate {
            ScopeBand::Member
        } else {
            scope_ceiling
        };
        (scope, Vitality::Untethered)
    } else if standing.hp.is_nan() || standing.hp <= thresholds.critical_hp {
        (ScopeBand::Member, Vitality::Exhausted)
    } else if scope_ceiling == ScopeBand::System || !request.enforce_level_gate {
        (scope_ceiling, Vitality::Healthy)
    } else {
        let mut achieved = ScopeBand::Member;
        for band in ScopeBand::ALL {
            if band > scope_ceiling {
                break;
            }
            let required = thresholds.minimum_level.get(&band).copied().unwrap_or(1);
            if standing.level >= required {
                achieved = band;
            }
        }
        (achieved, Vitality::Healthy)
    };

    let mut datatypes = BTreeSet::new();
    let mut privileges = BTreeSet::new();
    privileges.insert("read".to_owned());
    let mut held = Vec::new();
    for role in &names {
        let Some(entry) = vocabulary.catalog().get(role) else {
            continue;
        };
        if vitality == Vitality::Exhausted && entry.band > ScopeBand::Member {
            continue;
        }
        if entry.band > effective_scope {
            continue;
        }
        held.push(role.clone());
        datatypes.extend(entry.datatypes.iter().cloned());
        privileges.extend(entry.privileges.iter().cloned());
    }

    Ok(AuthorityBundle {
        subject: request.subject.clone(),
        scope_ceiling,
        effective_scope,
        vitality,
        roles: held,
        datatypes,
        privileges,
        standing: request.standing.clone(),
    })
}

/// A path governed by a custom auth role, with the standing that role requires.
#[derive(Debug, Clone)]
pub struct CustomRoleSpec {
    /// The subpath, relative to the tenant rail.
    pub path: String,
    /// The auth role a principal must have logged into.
    pub role_name: String,
    /// The scope that role requires.
    pub required_scope: ScopeBand,
    /// The privilege it requires.
    pub required_privilege: Option<String>,
    /// The standing attribute it requires, and the minimum.
    pub min_attribute: Option<(String, i64)>,
    /// The capabilities it grants.
    pub capabilities: Vec<String>,
}

/// A question about one path and one capability.
#[derive(Debug, Clone)]
pub struct AclRequest<'a> {
    /// The tenant's rail, including its mount and tenant segment, e.g. `kv/data/tenant-1/`.
    pub rail: &'a str,
    /// The path being reached, which must sit inside the rail.
    pub path: &'a str,
    /// The capability being used.
    pub capability: &'a str,
    /// The auth role the principal is logged into, when a custom role governs the path.
    pub auth_role: Option<&'a str>,
    /// The deployment's custom-governed paths.
    pub custom_specs: &'a [CustomRoleSpec],
}

/// The answer, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AclDecision {
    /// Whether the capability is allowed.
    pub allowed: bool,
    /// The reason, in a sentence a ledger can hold.
    pub reason: String,
    /// The path, normalised as it was evaluated.
    pub path: String,
    /// The capability asked about.
    pub capability: String,
}

impl AclDecision {
    fn deny(request: &AclRequest<'_>, reason: impl Into<String>) -> Self {
        Self {
            allowed: false,
            reason: reason.into(),
            path: request.path.trim_start_matches('/').to_owned(),
            capability: request.capability.to_owned(),
        }
    }

    fn allow(request: &AclRequest<'_>, reason: impl Into<String>) -> Self {
        Self {
            allowed: true,
            reason: reason.into(),
            path: request.path.trim_start_matches('/').to_owned(),
            capability: request.capability.to_owned(),
        }
    }
}

/// The segments of a path, or `None` if it carries an empty, `.` or `..` segment.
///
/// A trailing slash is ignored — a rail is naturally written with one — but an empty segment inside
/// the path is not: `a//b` and `a/../b` both name something other than what they appear to.
fn path_segments(path: &str) -> Option<Vec<&str>> {
    let trimmed = path.trim_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let mut segments = Vec::new();
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
        segments.push(segment);
    }
    Some(segments)
}

/// The capabilities a bundle's privileges authorise, with the exhausted circuit-breaker applied.
///
/// An exhausted principal keeps `read` and `list` and loses everything else, whatever its roles say.
#[must_use]
pub fn capabilities(bundle: &AuthorityBundle) -> BTreeSet<String> {
    // A privilege is a right a role confers; a capability is what a policy can name. The two
    // vocabularies are not the same, and the reference translates between them here:
    // read and list always, create and update for anything that mutates, delete for anything that
    // destroys. An exhausted principal keeps read and list and nothing else.
    let mut caps: BTreeSet<String> = ["read", "list"].iter().map(|c| (*c).to_owned()).collect();
    if bundle.vitality == Vitality::Exhausted {
        return caps;
    }
    let holds_any = |group: &[&str]| {
        bundle.privileges.iter().any(|privilege| {
            let lowered = privilege.to_ascii_lowercase();
            group.contains(&lowered.as_str())
        })
    };
    if holds_any(&["write", "create", "submit", "amend", "execute"]) {
        caps.extend(["create".to_owned(), "update".to_owned()]);
    }
    if holds_any(&["delete", "cancel", "admin"]) {
        caps.extend([
            "create".to_owned(),
            "update".to_owned(),
            "delete".to_owned(),
        ]);
    }
    caps
}

/// Decide one path and capability against a bundle.
///
/// The order is the reference's, and it matters: a path outside the rail is refused before any grant
/// is consulted, and a custom-governed path is refused unless the principal is logged into that role
/// *and* its standing satisfies it. A custom role path that fails its standing requirements is a
/// deny, never a fall-through to the standard datatype rule.
#[must_use]
pub fn evaluate_acl(bundle: &AuthorityBundle, request: &AclRequest<'_>) -> AclDecision {
    // Segments, not a string prefix. `kv/data/tenant-1` must not prefix-match `kv/data/tenant-10`,
    // and a path carrying `.` or `..` is refused before it is compared to anything.
    let (Some(path), Some(rail)) = (path_segments(request.path), path_segments(request.rail))
    else {
        return AclDecision::deny(
            request,
            "zero-trust deny: path has an empty or traversing segment",
        );
    };
    if path.len() <= rail.len() || path[..rail.len()] != rail[..] {
        return AclDecision::deny(request, "zero-trust deny: path is outside the tenant rail");
    }
    let subpath = path[rail.len()..].join("/");

    for spec in request.custom_specs {
        let spec_path = spec.path.trim_matches('/');
        if subpath == spec_path || subpath.starts_with(&format!("{spec_path}/")) {
            if request.auth_role != Some(spec.role_name.as_str()) {
                return AclDecision::deny(
                    request,
                    format!(
                        "reflected deny on {spec_path:?}: requires logging into custom auth role {:?}",
                        spec.role_name
                    ),
                );
            }
            if bundle.vitality != Vitality::Healthy {
                return AclDecision::deny(
                    request,
                    format!(
                        "custom role {:?} denied: vitality={}",
                        spec.role_name,
                        bundle.vitality.as_str()
                    ),
                );
            }
            if bundle.effective_scope < spec.required_scope {
                return AclDecision::deny(
                    request,
                    format!(
                        "custom role {:?} denied: effective_scope {:?} < {:?}",
                        spec.role_name, bundle.effective_scope, spec.required_scope
                    ),
                );
            }
            if let Some(privilege) = &spec.required_privilege
                && !bundle.privileges.contains(privilege)
            {
                return AclDecision::deny(
                    request,
                    format!(
                        "custom role {:?} denied: missing privilege {privilege:?}",
                        spec.role_name
                    ),
                );
            }
            if let Some((attribute, minimum)) = &spec.min_attribute {
                let actual = bundle
                    .standing
                    .as_ref()
                    .map_or(0, |standing| standing.attribute(attribute));
                if actual < *minimum {
                    return AclDecision::deny(
                        request,
                        format!(
                            "custom role {:?} denied: standing attribute {attribute}={actual} < \
                             {minimum}",
                            spec.role_name
                        ),
                    );
                }
            }
            if !spec.capabilities.iter().any(|c| c == request.capability) {
                return AclDecision::deny(
                    request,
                    format!(
                        "custom role {:?} does not grant capability {:?}",
                        spec.role_name, request.capability
                    ),
                );
            }
            return AclDecision::allow(
                request,
                format!("granted via custom role {:?} and standing", spec.role_name),
            );
        }
    }

    let caps = capabilities(bundle);
    if !caps.contains(request.capability) {
        return AclDecision::deny(
            request,
            format!(
                "capability {:?} not in {caps:?} (vitality={})",
                request.capability,
                bundle.vitality.as_str()
            ),
        );
    }

    if let Some(rest) = subpath.strip_prefix("datatypes/") {
        let datatype = rest.split('/').next().unwrap_or_default();
        let authorised: BTreeSet<String> = bundle
            .datatypes
            .iter()
            .map(|d| d.replace(' ', "_"))
            .collect();
        if (authorised.contains("ALL") && bundle.effective_scope == ScopeBand::System)
            || authorised.contains(datatype)
        {
            return AclDecision::allow(
                request,
                format!(
                    "granted by datatype {datatype:?} ({})",
                    bundle.effective_scope.as_str()
                ),
            );
        }
        return AclDecision::deny(
            request,
            format!("datatypes {authorised:?} do not cover {datatype:?}"),
        );
    }

    AclDecision::deny(request, format!("no grant matches subpath {subpath:?}"))
}

// --- entitlement scaling ----------------------------------------------------

/// A value a platform entitlement can take.
#[derive(Debug, Clone, PartialEq)]
pub enum Field {
    /// A flag.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// A scaled number, rounded to two places as the reference rounds it.
    Float(f64),
    /// A name.
    Text(String),
}

/// How a rule turns standing into an entitlement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// `base + (attribute / divisor) * multiplier`.
    Linear,
    /// True when the attribute (or privilege) reaches its threshold and the scope is high enough.
    ThresholdBool,
    /// Raise the platform role to `upgrade_role` under the same condition.
    RoleUpgrade,
}

/// One declarative scaling rule.
#[derive(Debug, Clone)]
pub struct ScalingRule {
    /// The entitlement field it writes.
    pub field: String,
    /// The standing attribute it reads (`str`, `int`, `con`, `per`, `level`).
    pub attribute: String,
    /// How it computes.
    pub mode: Mode,
    /// The base of a linear field.
    pub base: i64,
    /// The multiplier of a linear field.
    pub multiplier: i64,
    /// The divisor of a linear field, clamped to at least one.
    pub divisor: i64,
    /// The threshold for a threshold or upgrade rule.
    pub threshold: i64,
    /// The lowest scope index the rule applies at.
    pub min_scope_idx: u8,
    /// The highest scope index the rule applies at.
    pub max_scope_idx: u8,
    /// A privilege that satisfies the threshold on its own.
    pub privilege: Option<String>,
    /// The role a `RoleUpgrade` rule raises to.
    pub upgrade_role: Option<String>,
    /// What a linear or threshold field holds when the principal is exhausted.
    pub exhausted: Field,
    /// Whether a linear field is written as a float.
    pub is_float: bool,
}

impl ScalingRule {
    /// A linear rule with the reference's defaults.
    #[must_use]
    pub fn linear(field: &str, attribute: &str, base: i64, multiplier: i64) -> Self {
        Self {
            field: field.to_owned(),
            attribute: attribute.to_owned(),
            mode: Mode::Linear,
            base,
            multiplier,
            divisor: 1,
            threshold: 10,
            min_scope_idx: 0,
            max_scope_idx: 3,
            privilege: None,
            upgrade_role: None,
            exhausted: Field::Int(0),
            is_float: false,
        }
    }
}

/// A platform's entitlement profile.
#[derive(Debug, Clone, Default)]
pub struct PlatformProfile {
    /// The platform's name.
    pub platform: String,
    /// The lowest scope index at which the principal is enabled at all.
    pub min_enabled_scope_idx: u8,
    /// A privilege that enables the principal regardless of scope.
    pub enabled_by_privilege: Option<String>,
    /// An attribute and minimum that enable the principal regardless of scope.
    pub enabled_by_attr_threshold: Option<(String, i64)>,
    /// The role names by scope band, plus `exhausted`.
    pub scope_role_map: BTreeMap<String, String>,
    /// Fields every principal gets.
    pub static_defaults: BTreeMap<String, Field>,
    /// The scaling rules.
    pub rules: Vec<ScalingRule>,
}

impl PlatformProfile {
    /// Evaluate the entitlements for a bundle.
    #[must_use]
    pub fn evaluate(
        &self,
        bundle: &AuthorityBundle,
        standing: Option<&Standing>,
    ) -> BTreeMap<String, Field> {
        let scope_idx = bundle.effective_scope.index();
        let level = standing.map_or(1, |s| s.level);
        let attributes: BTreeMap<String, i64> =
            standing.map_or_else(BTreeMap::new, |s| s.attributes.clone());
        let value_of = |name: &str| -> i64 {
            if name == "level" {
                i64::from(level)
            } else {
                attributes.get(name).copied().unwrap_or(0)
            }
        };
        let exhausted = bundle.vitality == Vitality::Exhausted;

        let mut enabled = !exhausted && scope_idx >= self.min_enabled_scope_idx;
        // An override may lower the scope floor; it may not restore vitality. An exhausted principal
        // stays disabled however its privileges or attributes read.
        if !enabled
            && !exhausted
            && let Some(privilege) = &self.enabled_by_privilege
            && bundle.privileges.contains(privilege)
        {
            enabled = true;
        }
        if !enabled
            && !exhausted
            && let Some((attribute, minimum)) = &self.enabled_by_attr_threshold
            && value_of(attribute) >= *minimum
        {
            enabled = true;
        }

        let role = if exhausted {
            self.scope_role_map
                .get("exhausted")
                .cloned()
                .unwrap_or_else(|| "suspended".to_owned())
        } else {
            self.scope_role_map
                .get(bundle.effective_scope.as_str())
                .or_else(|| self.scope_role_map.get("member"))
                .cloned()
                .unwrap_or_else(|| "user".to_owned())
        };

        let mut out: BTreeMap<String, Field> = self.static_defaults.clone();
        out.insert("enabled".to_owned(), Field::Bool(enabled));
        out.insert("role".to_owned(), Field::Text(role));

        for rule in &self.rules {
            let value = value_of(&rule.attribute);
            let has_privilege = rule
                .privilege
                .as_ref()
                .is_some_and(|p| bundle.privileges.contains(p));
            match rule.mode {
                Mode::RoleUpgrade => {
                    if !exhausted
                        && scope_idx >= rule.min_scope_idx
                        && scope_idx <= rule.max_scope_idx
                        && (value >= rule.threshold || has_privilege)
                        && let Some(upgrade) = &rule.upgrade_role
                    {
                        out.insert("role".to_owned(), Field::Text(upgrade.clone()));
                    }
                }
                Mode::ThresholdBool => {
                    let field = if exhausted {
                        rule.exhausted.clone()
                    } else {
                        Field::Bool(
                            scope_idx >= rule.min_scope_idx
                                && (value >= rule.threshold || has_privilege),
                        )
                    };
                    out.insert(rule.field.clone(), field);
                }
                Mode::Linear => {
                    let field = if exhausted {
                        rule.exhausted.clone()
                    } else {
                        let divisor = rule.divisor.max(1);
                        let computed = rule.base + (value / divisor) * rule.multiplier;
                        if rule.is_float {
                            Field::Float(round2(computed as f64))
                        } else {
                            Field::Int(computed)
                        }
                    };
                    out.insert(rule.field.clone(), field);
                }
            }
        }
        out
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

// --- metadata safety --------------------------------------------------------

/// Sanitise a value that will be templated into a policy path.
///
/// A consumer that templates this value into a path must never see a separator or a wildcard, because
/// that is how a template becomes a wildcard grant. `*` alone becomes `ALL`; any other `*` or `/`
/// becomes `_`.
#[must_use]
pub fn sanitize_metadata_value(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed == "*" {
        return "ALL".to_owned();
    }
    trimmed.replace(['*', '/'], "_")
}

/// Refuse metadata whose key or value carries a separator or a wildcard.
///
/// # Errors
/// [`AuthorityError::Denied`] naming the offending key, because a templated policy path built from it
/// would be a different grant from the one the caller wrote.
pub fn validate_metadata(
    metadata: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, AuthorityError> {
    let mut out = BTreeMap::new();
    for (key, value) in metadata {
        if key.contains('/') || key.contains('*') || value.contains('/') || value.contains('*') {
            return Err(AuthorityError::Denied {
                name: key.clone(),
                code: "METADATA_INJECTION",
                detail: format!(
                    "metadata {key}={value:?} contains a path separator or wildcard, which a \
                     templated policy path would read as structure rather than as data"
                ),
            });
        }
        out.insert(key.clone(), value.clone());
    }
    Ok(out)
}
