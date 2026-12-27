//! The deployment-specific lists, supplied by the caller.
//!
//! The reference hardcoded four lists that describe exactly one deployment: the path its own
//! automation uses, the user agents of the scanners it watches for, and the path prefixes and file
//! suffixes it considers worth probing. None of those belong in a reusable crate -- they name
//! products, estates and one operator's own services -- so they arrive here as data.
//!
//! [`Rules::neutral`] carries no product and no estate name: the auth surface is the generic
//! vocabulary every site shares, the sensitive list is generic file names and directories, and the
//! scanner list and the own-automation path are **empty**, because "who is our own automation" and
//! "which scanner do we care about" are facts about a deployment that this crate cannot know.
//!
//! Comparisons are case-insensitive and are made against a lowered copy of the template and of each
//! user agent. Every list is kept sorted and de-duplicated, so two [`Rules`] built from the same
//! entries in a different order are equal and classify identically.

use std::fmt;

/// One way a path can be an authentication or administration surface.
///
/// The reference expressed all three shapes in one alternation. They stay separate here because the
/// middle one -- a versioned session path that names a product -- has to be supplied by the caller
/// rather than compiled in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AuthRule {
    /// The path starts with `/<prefix>`, case-insensitively. `/login` and `/login.php` both match
    /// `login`, exactly as the reference's prefix alternation did.
    Prefix(String),
    /// The path is `/<segment>` or `/<segment>/` and nothing else after it. `/admin` matches and
    /// `/admin/login` does not.
    Segment(String),
    /// The path is `/<prefix>/<one segment>/<suffix>`, case-insensitively: a session login under a
    /// versioned API namespace. The reference hardcoded one product's namespace here; the caller
    /// supplies its own.
    Nested {
        /// The namespace before the version segment, for example `service/client`.
        prefix: String,
        /// What the path continues with after the version segment, for example `login`.
        suffix: String,
    },
}

impl AuthRule {
    /// A path that starts with `/<prefix>`.
    pub fn prefix(prefix: &str) -> AuthRule {
        AuthRule::Prefix(lower_trimmed(prefix))
    }

    /// A path that is exactly `/<segment>` or `/<segment>/`.
    pub fn segment(segment: &str) -> AuthRule {
        AuthRule::Segment(lower_trimmed(segment))
    }

    /// A versioned session path: `/<prefix>/<segment>/<suffix>`.
    pub fn nested(prefix: &str, suffix: &str) -> AuthRule {
        AuthRule::Nested {
            prefix: lower_trimmed(prefix),
            suffix: lower_trimmed(suffix),
        }
    }

    /// Does this rule match a template that has already been lowered, with its leading `/` removed?
    fn matches(&self, rest: &str) -> bool {
        match self {
            AuthRule::Prefix(prefix) => rest.starts_with(prefix.as_str()),
            AuthRule::Segment(segment) => {
                rest == segment.as_str()
                    || rest
                        .strip_prefix(segment.as_str())
                        .is_some_and(|tail| tail == "/")
            }
            AuthRule::Nested { prefix, suffix } => {
                let Some(after_prefix) = rest
                    .strip_prefix(prefix.as_str())
                    .and_then(|tail| tail.strip_prefix('/'))
                else {
                    return false;
                };
                let mut parts = after_prefix.splitn(2, '/');
                let (Some(segment), Some(tail)) = (parts.next(), parts.next()) else {
                    return false;
                };
                !segment.is_empty() && tail.starts_with(suffix.as_str())
            }
        }
    }

    /// A stable rendering, for a caller writing a rule list into a manifest.
    pub fn as_str(&self) -> String {
        match self {
            AuthRule::Prefix(prefix) => format!("prefix:{prefix}"),
            AuthRule::Segment(segment) => format!("segment:{segment}"),
            AuthRule::Nested { prefix, suffix } => format!("nested:{prefix}/.../{suffix}"),
        }
    }
}

impl fmt::Display for AuthRule {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.as_str())
    }
}

/// The lists a classification depends on.
///
/// Build one with [`Rules::neutral`] and add what the deployment knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    own_automation: Option<String>,
    scanner_user_agents: Vec<String>,
    sensitive_prefixes: Vec<String>,
    sensitive_suffixes: Vec<String>,
    auth_rules: Vec<AuthRule>,
}

impl Rules {
    /// No lists at all: only the structural rules and the built-in status and routine-path rules
    /// apply. Nothing is our own automation, no scanner is named, and no path is sensitive.
    ///
    /// Useful for a caller that wants to supply every list itself, and for pinning the vectors
    /// against a list rather than against the default.
    pub fn empty() -> Rules {
        Rules {
            own_automation: None,
            scanner_user_agents: Vec::new(),
            sensitive_prefixes: Vec::new(),
            sensitive_suffixes: Vec::new(),
            auth_rules: Vec::new(),
        }
    }

    /// The neutral starting set: nothing is our own automation, no scanner is named, the auth
    /// surface is the generic one, and the sensitive list is generic file names.
    ///
    /// The auth surface is `login`, `signin`, `sign-in`, `auth`, `sso`, `oauth` as prefixes and
    /// `admin` as a whole segment -- the vocabulary the reference shared with every other site,
    /// not a product's namespace.
    pub fn neutral() -> Rules {
        Rules::empty()
            .with_auth(AuthRule::prefix("login"))
            .with_auth(AuthRule::prefix("signin"))
            .with_auth(AuthRule::prefix("sign-in"))
            .with_auth(AuthRule::prefix("auth"))
            .with_auth(AuthRule::prefix("sso"))
            .with_auth(AuthRule::prefix("oauth"))
            .with_auth(AuthRule::segment("admin"))
            .with_sensitive_prefix(".env")
            .with_sensitive_prefix(".git")
            .with_sensitive_prefix(".svn")
            .with_sensitive_prefix(".hg")
            .with_sensitive_prefix(".aws")
            .with_sensitive_prefix(".ssh")
            .with_sensitive_prefix(".ds_store")
            .with_sensitive_prefix("backup")
            .with_sensitive_prefix("config.json")
            .with_sensitive_prefix("config.php")
            .with_sensitive_prefix("config.yml")
            .with_sensitive_prefix("config.yaml")
            .with_sensitive_prefix("console")
            .with_sensitive_prefix("db.")
            .with_sensitive_prefix("debug/pprof")
            .with_sensitive_prefix("dump")
            .with_sensitive_prefix("metrics")
            .with_sensitive_prefix("server-info")
            .with_sensitive_prefix("server-status")
            .with_sensitive_prefix("vendor/")
            .with_sensitive_suffix(".asp")
            .with_sensitive_suffix(".aspx")
            .with_sensitive_suffix(".bak")
            .with_sensitive_suffix(".cgi")
            .with_sensitive_suffix(".gz")
            .with_sensitive_suffix(".jsp")
            .with_sensitive_suffix(".old")
            .with_sensitive_suffix(".php")
            .with_sensitive_suffix(".sql")
            .with_sensitive_suffix(".swp")
            .with_sensitive_suffix(".tar")
            .with_sensitive_suffix(".zip")
    }

    /// The one template that is this deployment's own automation, matched exactly.
    ///
    /// The reference compared against a hardcoded path. Nothing is our own automation until the
    /// caller says so, so the default is none.
    pub fn with_own_automation(mut self, template: &str) -> Rules {
        self.own_automation = Some(template.to_owned());
        self
    }

    /// A user agent that means "a scanner": matched as a case-insensitive substring, anywhere in
    /// the string, exactly as the reference's `scanner in ua_l` did.
    pub fn with_scanner(mut self, user_agent_fragment: &str) -> Rules {
        push_sorted(
            &mut self.scanner_user_agents,
            &lower_trimmed(user_agent_fragment),
        );
        self
    }

    /// A path prefix that exists only to be found by someone who is not a user.
    ///
    /// Matched as `/<prefix>` at the start of the template, case-insensitively, so a prefix with a
    /// trailing slash (`vendor/`) matches `/vendor/` and not `/vendor`.
    pub fn with_sensitive_prefix(mut self, prefix: &str) -> Rules {
        push_sorted(&mut self.sensitive_prefixes, &lower_trimmed(prefix));
        self
    }

    /// A file suffix that exists only to be found by someone who is not a user.
    ///
    /// Anchored at the end of the template, so `.zip` matches `/x.zip` and not `/x.zip.txt`.
    pub fn with_sensitive_suffix(mut self, suffix: &str) -> Rules {
        push_sorted(&mut self.sensitive_suffixes, &lower_trimmed(suffix));
        self
    }

    /// Another authentication or administration surface.
    pub fn with_auth(mut self, rule: AuthRule) -> Rules {
        push_sorted(&mut self.auth_rules, &rule);
        self
    }

    /// The own-automation template, if the caller named one.
    pub fn own_automation(&self) -> Option<&str> {
        self.own_automation.as_deref()
    }

    /// The configured scanner fragments, sorted.
    pub fn scanner_user_agents(&self) -> &[String] {
        &self.scanner_user_agents
    }

    /// The configured sensitive path prefixes, sorted, without a leading `/`.
    pub fn sensitive_prefixes(&self) -> &[String] {
        &self.sensitive_prefixes
    }

    /// The configured sensitive file suffixes, sorted.
    pub fn sensitive_suffixes(&self) -> &[String] {
        &self.sensitive_suffixes
    }

    /// The configured auth rules, sorted.
    pub fn auth_rules(&self) -> &[AuthRule] {
        &self.auth_rules
    }

    /// Is this template this deployment's own automation?
    pub(crate) fn is_own_automation(&self, template: &str) -> bool {
        self.own_automation
            .as_deref()
            .is_some_and(|own| own == template)
    }

    /// Does a lowered user agent contain a configured scanner fragment?
    pub(crate) fn matches_scanner(&self, lowered_user_agent: &str) -> bool {
        self.scanner_user_agents
            .iter()
            .any(|fragment| lowered_user_agent.contains(fragment.as_str()))
    }

    /// Does a lowered template name a sensitive path or carry a sensitive suffix?
    pub(crate) fn is_sensitive(&self, lowered_template: &str) -> bool {
        let by_suffix = self
            .sensitive_suffixes
            .iter()
            .any(|suffix| lowered_template.ends_with(suffix.as_str()));
        if by_suffix {
            return true;
        }
        let Some(rest) = lowered_template.strip_prefix('/') else {
            return false;
        };
        self.sensitive_prefixes
            .iter()
            .any(|prefix| rest.starts_with(prefix.as_str()))
    }

    /// Does a lowered template hit an auth surface?
    pub(crate) fn is_auth(&self, lowered_template: &str) -> bool {
        let Some(rest) = lowered_template.strip_prefix('/') else {
            return false;
        };
        self.auth_rules.iter().any(|rule| rule.matches(rest))
    }
}

/// [`Rules::neutral`] is the default, so an unconfigured [`Rules`] is never the one that matches
/// nothing.
impl Default for Rules {
    fn default() -> Rules {
        Rules::neutral()
    }
}

/// Lower a literal and drop a leading `/`, so a caller may write `/login` or `login`.
fn lower_trimmed(literal: &str) -> String {
    literal.trim_start_matches('/').to_lowercase()
}

/// Keep a list sorted and free of duplicates, so the collection a caller can observe has one order.
fn push_sorted<T: Ord + Clone>(list: &mut Vec<T>, entry: &T) {
    if let Err(position) = list.binary_search(entry) {
        list.insert(position, entry.clone());
    }
}
