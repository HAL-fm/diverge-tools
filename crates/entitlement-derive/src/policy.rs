//! The policy a derivation is judged against: the lane vocabulary, the reviewer role, the grant
//! grammar, the identity rule and the runtime markers.
//!
//! Every one of these is deployment vocabulary in the reference: eight lane names that are model
//! names, a reviewer role that is an estate identifier, a grant head that carries a gateway name and
//! four runtime markers that name products. Not one of them is built in here. A caller declares
//! them, so this crate holds no model name, no host, no pool, no gateway name and no default lane
//! set - and there is no `Default` that would smuggle one in.
//!
//! # What each part decides
//!
//! * [`LaneVocabulary`] answers *which* lanes exist and what each rule may admit.
//! * [`GrantGrammar`] answers what a grant text looks like, and what a basis calls the gateway.
//! * [`Identity`] answers how a record's identifier becomes a participant name.
//! * The runtime markers answer which record consumes inference, which is what turns a record with
//!   no entitlement into a [`Gap`](crate::Gap) rather than silence.
//! * The reviewer role answers whether a record holds the role that alone admits the reviewer lane.

use crate::{Refusal, require, sort_unique};

/// The lanes a policy declares, in the roles the derivation rules need.
///
/// The five lists are not interchangeable. A wildcard grant admits [`wildcard`](Self::wildcard); a
/// model scope admits a worker lane or the one lane its alias names; the reviewer role admits
/// [`reviewer`](Self::reviewer) alone. The reviewer lane is deliberately outside the wildcard set,
/// which is what makes "a wildcard grant never adds the reviewer lane" a property of the data rather
/// than a special case in the rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneVocabulary {
    worker: Vec<String>,
    wildcard: Vec<String>,
    reviewer: String,
    local: String,
    primary: String,
}

impl LaneVocabulary {
    /// Declare the vocabulary, ascending and without repeats.
    ///
    /// `local` and `primary` must be lanes the vocabulary holds, because a model scope that admitted
    /// a lane no other rule could name would grant an entitlement nothing could ever store.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] for an empty lane name, [`Refusal::DuplicateLane`] for a name repeated
    /// within one list, and [`Refusal::UnknownLane`] for a `local` or `primary` lane the vocabulary
    /// does not hold.
    pub fn new(
        worker: Vec<String>,
        wildcard: Vec<String>,
        reviewer: String,
        local: String,
        primary: String,
    ) -> Result<Self, Refusal> {
        let worker = named_lanes(worker)?;
        let wildcard = named_lanes(wildcard)?;
        for (field, lane) in [
            ("reviewer lane", &reviewer),
            ("local lane", &local),
            ("primary lane", &primary),
        ] {
            require(field, lane)?;
        }
        let vocabulary = Self {
            worker,
            wildcard,
            reviewer,
            local,
            primary,
        };
        for lane in [&vocabulary.local, &vocabulary.primary] {
            if !vocabulary.holds(lane) {
                return Err(Refusal::UnknownLane { lane: lane.clone() });
            }
        }
        Ok(vocabulary)
    }

    /// The lanes a model scope admits, ascending.
    #[must_use]
    pub fn worker(&self) -> &[String] {
        &self.worker
    }

    /// Every lane a wildcard grant admits, ascending. Never the reviewer lane.
    #[must_use]
    pub fn wildcard(&self) -> &[String] {
        &self.wildcard
    }

    /// The lane the reviewer role admits.
    #[must_use]
    pub fn reviewer(&self) -> &str {
        &self.reviewer
    }

    /// The lane a local-prefix alias admits.
    #[must_use]
    pub fn local(&self) -> &str {
        &self.local
    }

    /// The lane the reviewer-pool alias admits.
    #[must_use]
    pub fn primary(&self) -> &str {
        &self.primary
    }

    /// Whether this vocabulary declares a lane at all.
    ///
    /// True for any name in the worker list, the wildcard list or the reviewer lane. A name it does
    /// not hold cannot be granted, and an explicit profile that names one is refused
    /// ([`Refusal::UnknownLane`]) rather than quietly granting nothing.
    #[must_use]
    pub fn holds(&self, lane: &str) -> bool {
        lane == self.reviewer
            || self.worker.iter().any(|held| held == lane)
            || self.wildcard.iter().any(|held| held == lane)
    }
}

/// Check a list of lane names and put it in ascending order without repeats.
fn named_lanes(lanes: Vec<String>) -> Result<Vec<String>, Refusal> {
    for lane in &lanes {
        require("lane", lane)?;
    }
    let mut lanes = lanes;
    let mut seen: Vec<&str> = lanes.iter().map(String::as_str).collect();
    let before = seen.len();
    seen.sort_unstable();
    seen.dedup();
    if seen.len() != before {
        let repeat = first_repeat(&lanes);
        return Err(Refusal::DuplicateLane {
            lane: repeat.unwrap_or_default().to_owned(),
        });
    }
    sort_unique(&mut lanes);
    Ok(lanes)
}

/// The first name that appears twice, in the order the list was given.
fn first_repeat(lanes: &[String]) -> Option<&str> {
    lanes
        .iter()
        .enumerate()
        .find(|(index, lane)| {
            lanes
                .iter()
                .skip(index.saturating_add(1))
                .any(|other| other == *lane)
        })
        .map(|(_, lane)| lane.as_str())
}

/// The grant text a policy accepts, and the gateway a basis names.
///
/// A grant is [`head`](Self::head), one separator (`:` or `/`) and a scope. The head carries the
/// namespace and the gateway together, exactly as the caller spells them; `gateway` is the name a
/// basis reports, so a basis reads `grant <gateway>/<scope>` without this crate having to split a
/// string on a delimiter the gateway name might itself contain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantGrammar {
    head: String,
    gateway: String,
}

impl GrantGrammar {
    /// Declare the head and the gateway name.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] for an empty head or an empty gateway name.
    pub fn new(head: impl Into<String>, gateway: impl Into<String>) -> Result<Self, Refusal> {
        let head = head.into();
        let gateway = gateway.into();
        require("head", &head)?;
        require("gateway", &gateway)?;
        Ok(Self { head, gateway })
    }

    /// The literal a grant opens with, with no trailing separator.
    #[must_use]
    pub fn head(&self) -> &str {
        &self.head
    }

    /// The name a basis reports for this grammar's gateway.
    #[must_use]
    pub fn gateway(&self) -> &str {
        &self.gateway
    }
}

/// How a record's identifier becomes a participant name.
///
/// The reference takes the last colon-separated segment of the identifier (`short_name`, lines
/// 104-106), which is one deployment's spelling of an identifier. Here it is a declaration: no
/// separator means the identifier is the name, and a separator means everything after its last
/// occurrence is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Identity {
    separator: Option<char>,
}

impl Identity {
    /// The identifier is the participant name, unchanged.
    #[must_use]
    pub const fn whole() -> Self {
        Self { separator: None }
    }

    /// Everything after the last `separator` is the participant name.
    #[must_use]
    pub const fn after_last(separator: char) -> Self {
        Self {
            separator: Some(separator),
        }
    }

    /// The participant name for a raw identifier.
    ///
    /// An identifier whose last segment is empty - the separator and nothing after it - answers an
    /// empty name, which the derivation reports as an unidentifiable record rather than dropping.
    #[must_use]
    pub fn name<'a>(&self, identifier: &'a str) -> &'a str {
        match self.separator {
            Some(separator) => identifier
                .rsplit_once(separator)
                .map_or(identifier, |(_, last)| last),
            None => identifier,
        }
    }
}

/// Everything a derivation needs that is deployment vocabulary.
///
/// Built by [`Policy::new`] and refined by the `with_` methods, each of which answers a `Result`
/// because an empty marker, prefix or alias would silently change what a rule means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    lanes: LaneVocabulary,
    reviewer_role: String,
    grammar: GrantGrammar,
    identity: Identity,
    runtime_markers: Vec<String>,
    local_alias_prefix: Option<String>,
    reviewer_alias: Option<String>,
}

impl Policy {
    /// Declare the vocabulary, the reviewer role and the grant grammar.
    ///
    /// The identity rule defaults to [`Identity::whole`], there are no runtime markers and neither
    /// alias rule is declared: with none of them set, an alias admits the worker lanes, and no
    /// record is ever a gap. That is the least a policy can say.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] for an empty reviewer role.
    pub fn new(
        lanes: LaneVocabulary,
        reviewer_role: impl Into<String>,
        grammar: GrantGrammar,
    ) -> Result<Self, Refusal> {
        let reviewer_role = reviewer_role.into();
        require("role", &reviewer_role)?;
        Ok(Self {
            lanes,
            reviewer_role,
            grammar,
            identity: Identity::whole(),
            runtime_markers: Vec::new(),
            local_alias_prefix: None,
            reviewer_alias: None,
        })
    }

    /// Use this identity rule.
    #[must_use]
    pub fn with_identity(mut self, identity: Identity) -> Self {
        self.identity = identity;
        self
    }

    /// Declare the runtime markers that mean a record consumes inference.
    ///
    /// Markers are stored lowercased and matched as a case-insensitive substring of the record's
    /// runtime, which is what the reference does after stringifying whatever it found (`lines
    /// 140-142`). The stringification is gone - the runtime is a typed string here, so a list cannot
    /// be flattened into text and matched by accident - but the case-insensitive containment is
    /// kept, because a runtime line carries a version and a host beside the marker.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] for an empty marker, which would match every runtime.
    pub fn with_runtime_markers<I, S>(mut self, markers: I) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut declared = Vec::new();
        for marker in markers {
            let marker = marker.into();
            require("runtime_marker", &marker)?;
            declared.push(marker.to_ascii_lowercase());
        }
        sort_unique(&mut declared);
        self.runtime_markers = declared;
        Ok(self)
    }

    /// Declare the alias prefix that admits the local lane alone.
    ///
    /// The test is `starts_with` and case-sensitive, as in the reference (line 128), so `Local-1` is
    /// not a local alias when the prefix is `local-`.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] for an empty prefix, which would make every alias local.
    pub fn with_local_alias_prefix(mut self, prefix: impl Into<String>) -> Result<Self, Refusal> {
        let prefix = prefix.into();
        require("local_alias_prefix", &prefix)?;
        self.local_alias_prefix = Some(prefix);
        Ok(self)
    }

    /// Declare the alias that admits the primary lane alone.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] for an empty alias, which would make every alias primary.
    pub fn with_reviewer_alias(mut self, alias: impl Into<String>) -> Result<Self, Refusal> {
        let alias = alias.into();
        require("reviewer_alias", &alias)?;
        self.reviewer_alias = Some(alias);
        Ok(self)
    }

    /// The lane vocabulary.
    #[must_use]
    pub fn lanes(&self) -> &LaneVocabulary {
        &self.lanes
    }

    /// The role that alone admits the reviewer lane.
    #[must_use]
    pub fn reviewer_role(&self) -> &str {
        &self.reviewer_role
    }

    /// The grant grammar.
    #[must_use]
    pub fn grammar(&self) -> &GrantGrammar {
        &self.grammar
    }

    /// The identity rule.
    #[must_use]
    pub fn identity(&self) -> Identity {
        self.identity
    }

    /// The runtime markers, lowercased and ascending.
    #[must_use]
    pub fn runtime_markers(&self) -> &[String] {
        &self.runtime_markers
    }

    /// The alias prefix that admits the local lane, when one is declared.
    #[must_use]
    pub fn local_alias_prefix(&self) -> Option<&str> {
        self.local_alias_prefix.as_deref()
    }

    /// The alias that admits the primary lane, when one is declared.
    #[must_use]
    pub fn reviewer_alias(&self) -> Option<&str> {
        self.reviewer_alias.as_deref()
    }
}
