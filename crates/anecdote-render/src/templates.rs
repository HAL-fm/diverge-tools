//! The templates and the marker lists, as data.
//!
//! The reference carried its templates inline and its bridge pattern named one deployment: a chat
//! protocol, two bridge framework families, and its own classifier field. None of that belongs in
//! a reusable crate, so the text lives in [`Templates`] and the deployment's own words arrive
//! through [`Templates::with_marker`]. The six class markers that name no product -- "too many
//! connections", "out of memory", "unauthorized" and so on -- are compiled in, because they are the
//! generic operational vocabulary this crate exists to recognise.
//!
//! Every template is filled exactly once: a substituted value is never scanned for placeholders
//! again, so a container named `{time_str}` stays `{time_str}`.

use std::collections::{BTreeMap, BTreeSet};

use crate::event::Field;

/// The identifier of the template a literal `unclassified` selects.
pub const UNCLASSIFIED_ID: &str = "UNCLASSIFIED_RUNTIME_FAULT";

/// The identifier of the template nothing matched selects.
pub const GENERIC_ID: &str = "GENERIC_APPLICATION_FAULT";

/// The fault classes, in the order the marker scan tries them.
///
/// The order is the contract: first match wins, so the database class before the authentication
/// class makes `could not connect to server: token signature invalid` a database fault. The same
/// order is the order of [`FaultClass::ALL`] and the order [`Templates::neutral`] fills the class
/// list in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FaultClass {
    /// The connection pool or the database refused work.
    DbConnectionExhaustion,
    /// The workload hit its memory ceiling.
    OomMemoryCeiling,
    /// An authentication, authorization or TLS handshake was rejected.
    AuthSecurityRejection,
    /// An upstream dependency did not answer in time.
    UpstreamTimeout,
    /// The application raised an unhandled fault.
    RuntimePanic,
    /// A cross-network bridge failed to synchronise.
    BridgeSyncFault,
}

/// The six classes, in declared order.
const CLASSES: [FaultClass; 6] = [
    FaultClass::DbConnectionExhaustion,
    FaultClass::OomMemoryCeiling,
    FaultClass::AuthSecurityRejection,
    FaultClass::UpstreamTimeout,
    FaultClass::RuntimePanic,
    FaultClass::BridgeSyncFault,
];

/// The generic phrases each class is recognised by.
///
/// These are the reference's own alternations minus the deployment vocabulary: a case-insensitive
/// **substring** test, which is why `oom` matches inside `boom`. The lists are in the reference's
/// order inside a class, which does not matter for a match and does matter for a reader comparing
/// the two.
const DB_PHRASES: [&str; 8] = [
    "too many connections",
    "connection refused",
    "pool exhausted",
    "could not connect to server",
    "connection timeout",
    "remaining connection slots",
    "deadlock detected",
    "connection reset by peer",
];

const OOM_PHRASES: [&str; 5] = [
    "out of memory",
    "oom",
    "killed process",
    "cannot allocate memory",
    "memory cgroup out of memory",
];

const AUTH_PHRASES: [&str; 10] = [
    "jwt expired",
    "token signature invalid",
    "unauthorized",
    "401 unauthorized",
    "permission denied",
    "access_denied",
    "tls handshake error",
    "bad certificate",
    "forbidden",
    "403 forbidden",
];

const UPSTREAM_PHRASES: [&str; 7] = [
    "gateway timeout",
    "504 gateway",
    "502 bad gateway",
    "upstream request timeout",
    "deadline exceeded",
    "timed out",
    "context deadline exceeded",
];

const PANIC_PHRASES: [&str; 7] = [
    "panic:",
    "fatal error:",
    "segmentation fault",
    "segfault",
    "nullpointerexception",
    "uncaught exception",
    "core dumped",
];

const BRIDGE_PHRASES: [&str; 1] = ["bridge sync failed"];

impl FaultClass {
    /// Every class, in declared order. This is the marker scan's order.
    pub const ALL: [FaultClass; 6] = CLASSES;

    /// The name a caller passes as a fault class.
    pub fn as_str(self) -> &'static str {
        match self {
            FaultClass::DbConnectionExhaustion => "db_connection_exhaustion",
            FaultClass::OomMemoryCeiling => "oom_memory_ceiling",
            FaultClass::AuthSecurityRejection => "auth_security_rejection",
            FaultClass::UpstreamTimeout => "upstream_timeout",
            FaultClass::RuntimePanic => "runtime_panic",
            FaultClass::BridgeSyncFault => "bridge_sync_fault",
        }
    }

    /// The identifier an anecdote for this class carries.
    pub fn id(self) -> &'static str {
        match self {
            FaultClass::DbConnectionExhaustion => "DB_CONNECTION_EXHAUSTION",
            FaultClass::OomMemoryCeiling => "OOM_MEMORY_CEILING",
            FaultClass::AuthSecurityRejection => "AUTH_SECURITY_REJECTION",
            FaultClass::UpstreamTimeout => "UPSTREAM_TIMEOUT",
            FaultClass::RuntimePanic => "RUNTIME_PANIC",
            FaultClass::BridgeSyncFault => "BRIDGE_SYNC_FAULT",
        }
    }

    /// The class a name denotes, or `None` when the name is not a class.
    ///
    /// The comparison is exact: `OOM_MEMORY_CEILING` is the identifier, not the name, and is not a
    /// class. An unknown name falls through to the marker scan, which
    /// [`Anecdote::selector`](crate::Anecdote::selector) then reports.
    pub fn from_name(name: &str) -> Option<FaultClass> {
        CLASSES.into_iter().find(|class| class.as_str() == name)
    }

    /// The generic phrases this class is recognised by, already lower case.
    fn phrases(self) -> &'static [&'static str] {
        match self {
            FaultClass::DbConnectionExhaustion => &DB_PHRASES,
            FaultClass::OomMemoryCeiling => &OOM_PHRASES,
            FaultClass::AuthSecurityRejection => &AUTH_PHRASES,
            FaultClass::UpstreamTimeout => &UPSTREAM_PHRASES,
            FaultClass::RuntimePanic => &PANIC_PHRASES,
            FaultClass::BridgeSyncFault => &BRIDGE_PHRASES,
        }
    }
}

/// How loud an anecdote is. Ordered by severity, so `Medium < High < Critical`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Severity {
    /// A single transaction failed or was delayed.
    #[default]
    Medium,
    /// A subsystem failed, or a status at or above 500 was returned.
    High,
    /// A workload was recycled.
    Critical,
}

impl Severity {
    /// The word the headline and the severity bulletin carry.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Medium => "MEDIUM",
            Severity::High => "HIGH",
            Severity::Critical => "CRITICAL",
        }
    }
}

impl std::fmt::Display for Severity {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The text one class renders.
///
/// `narrative` may use `{time_str}`, `{container}` and `{status_code}`; `headline` is meant to use
/// `{container}`, and the generic headline does. Any other `{...}` is refused with
/// [`RenderError::UnknownPlaceholder`](crate::RenderError::UnknownPlaceholder) at render, and an
/// unclosed `{` with [`RenderError::UnclosedPlaceholder`](crate::RenderError::UnclosedPlaceholder).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassTemplate {
    /// The short name, without the severity prefix and the tenant suffix.
    pub headline: String,
    /// The sentence the narrative is built from.
    pub narrative: String,
    /// What a customer saw.
    pub impact: String,
    /// What the reader should do.
    pub guidance: String,
    /// The severity the headline carries, and the generic path does not.
    pub severity: Severity,
    /// Whether this class asks for action when no decision says otherwise.
    pub action_required: bool,
}

impl ClassTemplate {
    /// A template whose severity and action requirement are the reference's defaults for the class
    /// it belongs to.
    fn new(
        headline: &str,
        narrative: &str,
        impact: &str,
        guidance: &str,
        severity: Severity,
        action_required: bool,
    ) -> ClassTemplate {
        ClassTemplate {
            headline: headline.to_owned(),
            narrative: narrative.to_owned(),
            impact: impact.to_owned(),
            guidance: guidance.to_owned(),
            severity,
            action_required,
        }
    }
}

/// The text the generic path renders.
///
/// The reference built the generic headline and narrative per event, which is why its generic path
/// formatted twice. Here they are data like every other template, and `narrative` may use the same
/// three placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericTemplate {
    /// The short name; it is the only headline that names the container.
    pub headline: String,
    /// The sentence the narrative is built from.
    pub narrative: String,
    /// What a customer saw.
    pub impact: String,
    /// What the reader should do.
    pub guidance: String,
}

/// The templates and marker lists a render reads.
///
/// [`Templates::neutral`] names no product, no estate and no chat protocol. A deployment adds its
/// own vocabulary with [`Templates::with_marker`] and its own log link with
/// [`Templates::with_log_url`].
///
/// Equality is by value, and the marker lists are sets, so two tables built from the same markers in
/// a different order are equal and render identically.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Templates {
    classes: [ClassTemplate; 6],
    unclassified: ClassTemplate,
    generic: GenericTemplate,
    log_url: String,
    markers: BTreeMap<FaultClass, BTreeSet<String>>,
}

impl Default for Templates {
    fn default() -> Templates {
        Templates::neutral()
    }
}

impl Templates {
    /// The neutral table: the reference's text with every deployment name taken out.
    ///
    /// The log link is `https://logs.invalid/container/{container}` -- `.invalid` is the reserved
    /// name that can never resolve, so the default link is obviously a placeholder. No marker list
    /// is populated: which words mean "a bridge fault" in a deployment is a fact this crate cannot
    /// know.
    pub fn neutral() -> Templates {
        Templates {
            classes: [
                ClassTemplate::new(
                    "Database Connection Congestion",
                    "At {time_str}, {container} faced temporary database connection pool starvation. \
                     Upstream queries queued momentarily before failing gracefully.",
                    "Transient latency spike or temporary 503 error on active user queries.",
                    "Connection pools are automatically recycling. No data was corrupted.",
                    Severity::High,
                    false,
                ),
                ClassTemplate::new(
                    "Workload Memory Ceiling Reached",
                    "At {time_str}, {container} exceeded its designated memory threshold while \
                     handling high throughput and was recycled by the host supervisor.",
                    "Brief service interruption (< 5 seconds) while the workload spun back up.",
                    "Container successfully restarted. Caches are warming up.",
                    Severity::Critical,
                    false,
                ),
                ClassTemplate::new(
                    "Authentication / Security Handshake Rejection",
                    "At {time_str}, an inbound request to {container} was rejected due to an \
                     expired/invalid cryptographic session token or TLS certificate mismatch.",
                    "The client was prompted to re-authenticate or refresh their credentials.",
                    "Inspect client auth token expiry settings or TLS trust stores.",
                    Severity::Medium,
                    true,
                ),
                ClassTemplate::new(
                    "Upstream Dependency Delay",
                    "At {time_str}, {container} experienced a delay waiting on an external \
                     dependency or microservice API response.",
                    "Client requests took longer than standard SLA or encountered a 504 timeout.",
                    "Downstream retries are actively managing the backlog.",
                    Severity::Medium,
                    false,
                ),
                ClassTemplate::new(
                    "Unhandled Application Exception",
                    "At {time_str}, {container} encountered an unexpected runtime fault resulting in \
                     an unhandled exception.",
                    "Specific transaction could not be completed.",
                    "Error payload has been captured for engineers with log-viewer drill-down.",
                    Severity::High,
                    true,
                ),
                ClassTemplate::new(
                    "Cross-Network Bridge Synchronization Fault",
                    "At {time_str}, {container} experienced a message exchange or synchronization \
                     failure across federated bridge infrastructure.",
                    "Cross-network messages were delayed or rejected.",
                    "Inspect bridge service registration tokens and bridge network state.",
                    Severity::High,
                    true,
                ),
            ],
            unclassified: ClassTemplate::new(
                "Unrecognized Runtime Fault",
                "At {time_str}, {container} encountered an unclassified runtime event that did not \
                 match known operational signatures.",
                "Unrecognized runtime behavior; event telemetry captured for engineering triage.",
                "Review the event in the log viewer and define an operational procedure if \
                 recurring.",
                Severity::High,
                false,
            ),
            generic: GenericTemplate {
                headline: "Application Anomaly in {container}".to_owned(),
                narrative: "At {time_str}, {container} returned status code {status_code} while \
                            processing a workload transaction."
                    .to_owned(),
                impact: "Single transaction failure.".to_owned(),
                guidance: "Engineers are alerted; telemetry captured in the log viewer.".to_owned(),
            },
            log_url: "https://logs.invalid/container/{container}".to_owned(),
            markers: BTreeMap::new(),
        }
    }

    /// Replace one class's template.
    #[must_use]
    pub fn with_template(mut self, class: FaultClass, template: ClassTemplate) -> Templates {
        *self.template_mut(class) = template;
        self
    }

    /// Replace the template a literal `unclassified` selects.
    #[must_use]
    pub fn with_unclassified(mut self, template: ClassTemplate) -> Templates {
        self.unclassified = template;
        self
    }

    /// Replace the generic template.
    #[must_use]
    pub fn with_generic(mut self, template: GenericTemplate) -> Templates {
        self.generic = template;
        self
    }

    /// Replace the log-link template. It may use the same three placeholders a narrative may.
    #[must_use]
    pub fn with_log_url(mut self, log_url: impl Into<String>) -> Templates {
        self.log_url = log_url.into();
        self
    }

    /// Add a marker for one class: a phrase that makes a line that class's fault, matched
    /// case-insensitively as a substring.
    ///
    /// This is where a deployment's own vocabulary goes -- the words of the bridge products and the
    /// chat protocol it runs, and the classifier field it writes. An empty marker would match every
    /// line, so it is ignored rather than stored.
    #[must_use]
    pub fn with_marker(mut self, class: FaultClass, marker: impl AsRef<str>) -> Templates {
        let lowered = lower_ascii(marker.as_ref());
        if !lowered.is_empty() {
            self.markers.entry(class).or_default().insert(lowered);
        }
        self
    }

    /// The template for one class.
    ///
    /// Every table carries all six, so this is total: a class a table does not carry cannot be
    /// spelled.
    #[must_use]
    pub fn template(&self, class: FaultClass) -> &ClassTemplate {
        let [db, oom, auth, upstream, panic, bridge] = &self.classes;
        match class {
            FaultClass::DbConnectionExhaustion => db,
            FaultClass::OomMemoryCeiling => oom,
            FaultClass::AuthSecurityRejection => auth,
            FaultClass::UpstreamTimeout => upstream,
            FaultClass::RuntimePanic => panic,
            FaultClass::BridgeSyncFault => bridge,
        }
    }

    /// The template for one class, to replace.
    fn template_mut(&mut self, class: FaultClass) -> &mut ClassTemplate {
        let [db, oom, auth, upstream, panic, bridge] = &mut self.classes;
        match class {
            FaultClass::DbConnectionExhaustion => db,
            FaultClass::OomMemoryCeiling => oom,
            FaultClass::AuthSecurityRejection => auth,
            FaultClass::UpstreamTimeout => upstream,
            FaultClass::RuntimePanic => panic,
            FaultClass::BridgeSyncFault => bridge,
        }
    }

    /// The template a literal `unclassified` selects.
    #[must_use]
    pub fn unclassified(&self) -> &ClassTemplate {
        &self.unclassified
    }

    /// The generic template.
    #[must_use]
    pub fn generic(&self) -> &GenericTemplate {
        &self.generic
    }

    /// The log-link template, with its `{container}` placeholder.
    #[must_use]
    pub fn log_url(&self) -> &str {
        &self.log_url
    }

    /// The markers registered for one class, sorted and de-duplicated.
    #[must_use]
    pub fn markers(&self, class: FaultClass) -> Option<&BTreeSet<String>> {
        self.markers.get(&class)
    }

    /// Does a message carry this class's markers?
    ///
    /// The test is the one the render runs: a compiled phrase, a caller marker, or -- for the
    /// bridge class only -- a `bridge=` marker followed by at least one word character, each
    /// matched case-insensitively as a substring. It answers for the class alone, so a caller can
    /// ask which classes a line carries without asking which one wins.
    #[must_use]
    pub fn recognizes(&self, class: FaultClass, message: &str) -> bool {
        self.matches(class, &lower_ascii(message))
    }

    /// Does a lowered message match one class?
    ///
    /// A compiled phrase, a caller marker, or -- for the bridge class only -- a `bridge=` marker
    /// followed by at least one word character. The bridge's structural form is compiled in because
    /// `bridge=` names no product; the chat protocol and the bridge frameworks the reference also
    /// matched are caller markers.
    pub(crate) fn matches(&self, class: FaultClass, lowered: &str) -> bool {
        if class
            .phrases()
            .iter()
            .any(|phrase| lowered.contains(phrase))
        {
            return true;
        }
        if self.markers.get(&class).is_some_and(|markers| {
            markers
                .iter()
                .any(|marker| lowered.contains(marker.as_str()))
        }) {
            return true;
        }
        class == FaultClass::BridgeSyncFault && bridge_word(lowered).is_some()
    }
}

/// The word after the first `bridge=` that has one, taken from `haystack` verbatim.
///
/// The reference searched for `bridge=(\w+)`: the first occurrence with at least one word
/// character after it, so `bridge=` alone does not match and `bridge=a-b` yields `a`. A word
/// character is an ASCII letter, digit or underscore here; the reference's `\w` also accepted other
/// scripts' letters, which no marker this crate ships needs.
pub(crate) fn bridge_word(haystack: &str) -> Option<&str> {
    const MARKER: &str = "bridge=";
    let mut from = 0usize;
    loop {
        let rest = haystack.get(from..)?;
        let found = rest.find(MARKER)?;
        let start = from.checked_add(found)?.checked_add(MARKER.len())?;
        let tail = haystack.get(start..)?;
        let end = tail
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
            .count();
        if end > 0 {
            return tail.get(..end);
        }
        from = start;
    }
}

/// Lower case the ASCII letters and leave every other byte alone.
///
/// This is the reference's `(?i)` for the ASCII phrases this crate matches, and it never changes a
/// string's length, so an offset into the lowered text is an offset into the original.
pub(crate) fn lower_ascii(text: &str) -> String {
    text.to_ascii_lowercase()
}

/// The text a field carries, or the default the reference used when the field was absent.
pub(crate) fn text_or<'a>(field: Field<'a>, default: &'a str) -> Option<&'a str> {
    match field {
        Field::Text(value) => Some(value),
        Field::Absent => Some(default),
        Field::Null | Field::Integer(_) | Field::Boolean(_) => None,
    }
}
