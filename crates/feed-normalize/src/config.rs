//! Everything a source shape knows that this crate is not allowed to know.
//!
//! A ghost-user prefix, a homeserver, a room marker, a bridge label, an event kind, the tags that
//! mean "settled" and the thresholds that separate a claim from a contested one are all facts about
//! one deployment. They arrive here as data. There is no default prefix, no default homeserver, no
//! default room id and no default threshold anywhere in this crate: [`Config::empty`] is what a
//! mapper uses when the caller supplies nothing, and every one of its lists is empty.
//!
//! # What an empty config does, stated rather than discovered
//!
//! - **Microblog statuses** need no configuration at all, and an empty config maps them exactly as a
//!   full one does: the source shape carries everything this crate reads.
//! - **Link-aggregator posts** map their ids, bodies, attachments and counts, but no community is
//!   recovered from a tag because no tag prefix is declared, no mention link is built because no
//!   template is declared, and **no lifecycle state is derived**: with no thresholds there is no
//!   rule to apply, so `epistemic` is `None` instead of a guess. The counts are still recorded, so a
//!   caller can derive the state itself.
//! - **Chat room events** are all refused. The kinds that count as a message and as a post are
//!   declared, so with none declared there is nothing to map and `parse_event` returns `None` for
//!   every event. That is the reference's behaviour for an event kind it did not know, applied to an
//!   empty declaration instead of a hardcoded list.
//! - Every sender is [`Bridge::Native`], every handle is the sender's local part unchanged, and
//!   `local` is `None` because no homeserver was declared to compare against.

use crate::record::Bridge;

/// Everything the caller has to say, in one value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// The link-aggregator rules.
    pub aggregator: AggregatorRules,
    /// The chat room rules.
    pub chat: ChatRules,
}

impl Config {
    /// A config with nothing declared. This is what a mapper uses when the caller supplies none.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            aggregator: AggregatorRules::empty(),
            chat: ChatRules::empty(),
        }
    }

    /// Whether nothing at all is declared.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.aggregator == AggregatorRules::empty() && self.chat == ChatRules::empty()
    }

    /// Check the declaration for the mistakes a caller can make while writing it.
    ///
    /// The mappers do not call this: a mapper is a pure function over what it was handed, and a
    /// config that is wrong is the caller's to refuse once at load rather than to have re-checked on
    /// every record. Nothing here changes what a mapper *does* with a bad config - a rule with no
    /// marker never matches, a rule naming an undeclared bridge still matches and shapes the handle
    /// verbatim - it only lets a caller find out before the first record arrives.
    ///
    /// # Errors
    ///
    /// See [`ConfigError`].
    pub fn validate(&self) -> Result<(), ConfigError> {
        for bridge in &self.chat.bridges {
            if bridge.label.is_empty() {
                return Err(ConfigError::EmptyPattern {
                    field: "bridge label",
                });
            }
        }
        let mut seen: Vec<&str> = Vec::new();
        for bridge in &self.chat.bridges {
            if seen.contains(&bridge.label.as_str()) {
                return Err(ConfigError::DuplicateBridge {
                    label: bridge.label.clone(),
                });
            }
            seen.push(&bridge.label);
        }
        for rule in &self.chat.bridge_rules {
            let (pattern, label) = match rule {
                BridgeRule::Room { marker, label } => (marker, label),
                BridgeRule::Sender { prefix, label } => (prefix, label),
                BridgeRule::Event { prefix, label } => (prefix, label),
            };
            if pattern.is_empty() {
                return Err(ConfigError::EmptyPattern {
                    field: "bridge rule pattern",
                });
            }
            if !self
                .chat
                .bridges
                .iter()
                .any(|bridge| &bridge.label == label)
            {
                return Err(ConfigError::UnknownBridge {
                    label: label.clone(),
                });
            }
        }
        for homeserver in &self.chat.homeservers {
            if homeserver.is_empty() {
                return Err(ConfigError::EmptyPattern {
                    field: "homeserver",
                });
            }
        }
        for kind in self.chat.message_kinds.iter().chain(&self.chat.post_kinds) {
            if kind.is_empty() {
                return Err(ConfigError::EmptyPattern {
                    field: "event kind",
                });
            }
        }
        for marker in &self.aggregator.epistemic.graduation_markers {
            if marker.is_empty() {
                return Err(ConfigError::EmptyPattern {
                    field: "graduation marker",
                });
            }
        }
        if let Some(prefix) = &self.aggregator.community_prefix
            && prefix.is_empty()
        {
            return Err(ConfigError::EmptyPattern {
                field: "community prefix",
            });
        }
        Ok(())
    }
}

/// A declaration this crate cannot use, with a stable code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// A pattern, label or name that is present but empty can never match anything.
    EmptyPattern {
        /// Which declaration it was.
        field: &'static str,
    },
    /// A bridge rule names a label the bridge table does not declare.
    UnknownBridge {
        /// The label the rule asked for.
        label: String,
    },
    /// Two bridge entries share a label, so the shape of that label is ambiguous.
    DuplicateBridge {
        /// The label written twice.
        label: String,
    },
}

impl ConfigError {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyPattern { .. } => "empty_pattern",
            Self::UnknownBridge { .. } => "unknown_bridge",
            Self::DuplicateBridge { .. } => "duplicate_bridge",
        }
    }
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyPattern { field } => {
                write!(f, "the {field} declaration is empty, so it can never match")
            }
            Self::UnknownBridge { label } => write!(
                f,
                "a rule names the bridge {label:?}, which the bridge table does not declare"
            ),
            Self::DuplicateBridge { label } => {
                write!(f, "the bridge {label:?} is declared twice")
            }
        }
    }
}

impl std::error::Error for ConfigError {}

/// The rules for mapping link-aggregator post views.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AggregatorRules {
    /// The prefix that marks a tag as a community label, for example `!`.
    ///
    /// `None` means no tag is treated as a community, so the community is only ever the one the
    /// source states in its own field.
    pub community_prefix: Option<String>,
    /// A template that turns a mention-shaped tag into a link.
    ///
    /// The placeholders are `{user}` and `{host}`; a tag that is not `@user@host` is not templated.
    /// `None` means every tag keeps the link the source gave and nothing is invented.
    pub mention_url_template: Option<String>,
    /// The lifecycle rules.
    pub epistemic: EpistemicRules,
}

impl AggregatorRules {
    /// Rules with nothing declared.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            community_prefix: None,
            mention_url_template: None,
            epistemic: EpistemicRules::empty(),
        }
    }
}

/// How a post's lifecycle state is decided.
///
/// The reference decided this with four constants in its source. Here they are data, because what
/// counts as "enough agreement" is a property of a community, not of a mapper.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EpistemicRules {
    /// Tags that mean the claim has been settled, compared case-insensitively.
    pub crystallized_tags: Vec<String>,
    /// Further tags that mean the same thing, kept separate because the reference had two words.
    pub graduated_tags: Vec<String>,
    /// Identifier prefixes that mark a settled claim inside the body, for example `urn:example:`.
    ///
    /// Ordered: when more than one marker is present, the one that appears earliest in the body wins,
    /// and a tie is broken by this declaration order.
    pub graduation_markers: Vec<String>,
    /// The counts that separate a hypothesis from a contested or corroborated one.
    ///
    /// `None` means the crate does not classify at all: the counts are recorded and `epistemic` is
    /// `None`, because a threshold nobody declared is not a threshold this crate may invent. The tag
    /// and marker rules still apply, since they name nothing numeric.
    pub thresholds: Option<EpistemicThresholds>,
}

impl EpistemicRules {
    /// Rules with nothing declared.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            crystallized_tags: Vec::new(),
            graduated_tags: Vec::new(),
            graduation_markers: Vec::new(),
            thresholds: None,
        }
    }

    /// Whether any tag or marker is declared, so that a settled claim can be recognised without
    /// thresholds.
    #[must_use]
    pub fn has_markers(&self) -> bool {
        !self.crystallized_tags.is_empty()
            || !self.graduated_tags.is_empty()
            || !self.graduation_markers.is_empty()
    }
}

/// The four counts that decide the lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EpistemicThresholds {
    /// At or above this many replies, and at or below [`Self::contested_score_ceiling`], a post with
    /// any downvote at all is contested.
    pub contested_comments: i64,
    /// The score ceiling that pairs with [`Self::contested_comments`].
    pub contested_score_ceiling: i64,
    /// At or above this score, a post is corroborated.
    pub corroborated_score: i64,
    /// At or above this many upvotes with no downvote at all, a post is corroborated.
    pub corroborated_upvotes: i64,
}

impl Default for EpistemicThresholds {
    /// The reference's own four constants, so a caller porting from it has a value to start from.
    ///
    /// Nothing in this crate reads this default on its own: [`EpistemicRules::thresholds`] is `None`
    /// until a caller sets it, and `None` means "do not classify".
    fn default() -> Self {
        Self {
            contested_comments: 5,
            contested_score_ceiling: 2,
            corroborated_score: 5,
            corroborated_upvotes: 3,
        }
    }
}

/// How a chat room's senders, kinds and attachments are read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatRules {
    /// The bridges this deployment has, and how each one encodes a handle.
    pub bridges: Vec<BridgeEntry>,
    /// The ordered rules that decide which bridge a sender, room or event kind belongs to.
    ///
    /// The first rule that matches wins, so the order the caller writes is the priority order. The
    /// reference's own order - its agent room, then its agent prefix, then its microblog prefix and
    /// event kind, then its chat bridge, then its phone bridge - is what the shipped test config
    /// declares, not something this crate knows.
    pub bridge_rules: Vec<BridgeRule>,
    /// The homeservers this deployment is: the ones a sender can be local to.
    pub homeservers: Vec<String>,
    /// The event kinds that carry a message.
    pub message_kinds: Vec<String>,
    /// The event kinds that carry a post rather than a message.
    pub post_kinds: Vec<String>,
    /// The message types whose body is text. Any other stated type has no body text.
    pub text_message_types: Vec<String>,
    /// The message types that carry media, and what kind.
    ///
    /// Checked before the MIME type, which is what the reference's order did: its video message type
    /// beat an audio MIME type.
    pub media_kinds: Vec<MediaKindRule>,
    /// The body prefixes that name an attachment when the event states no location itself.
    ///
    /// For example `attachment://`. `None` of these declared means the location must be stated.
    pub pointer_prefixes: Vec<String>,
    /// A prefix that builds a record's canonical location from its room and id.
    ///
    /// The result is `<prefix>room/<room>/<id>`. `None` means no location is invented, so a record
    /// with no permalink of its own has `url == None`.
    pub venue_prefix: Option<String>,
}

impl ChatRules {
    /// Rules with nothing declared.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            bridges: Vec::new(),
            bridge_rules: Vec::new(),
            homeservers: Vec::new(),
            message_kinds: Vec::new(),
            post_kinds: Vec::new(),
            text_message_types: Vec::new(),
            media_kinds: Vec::new(),
            pointer_prefixes: Vec::new(),
            venue_prefix: None,
        }
    }
}

/// One bridge: the caller's label for it, and how its users' handles are encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeEntry {
    /// The label a matched rule reports, and the label a record carries.
    pub label: String,
    /// How a ghost user's local part decodes into a handle.
    pub shape: HandleShape,
}

/// How a bridged sender's local part becomes a handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandleShape {
    /// Unchanged. The local part already is the handle.
    Verbatim,
    /// Split at the last `_` into `user@host`; unchanged when there is no `_`.
    ///
    /// A local part that begins with `+` is kept verbatim even when it holds an `_`: it names a
    /// number rather than an account, and the reference made the same exception. That is a property
    /// of the shape, not of a deployment, which is why it lives here and not in the config.
    AccountAtHost,
    /// Prefix the local part with `scheme` and a colon, for a numeric remote id.
    Labelled {
        /// The scheme the handle carries, for example `chat`.
        scheme: String,
    },
    /// Unchanged, and a display name of the form `<label> [handle]` when the event states none.
    Agent {
        /// The word the fallback display name puts in front of the handle.
        label: String,
    },
}

/// One rule in the ordered bridge detection list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeRule {
    /// Match a room by its whole id.
    Room {
        /// The room id that means this bridge.
        marker: String,
        /// The bridge label the room belongs to.
        label: String,
    },
    /// Match a sender by the prefix of its local part.
    Sender {
        /// The prefix a ghost user's local part begins with.
        prefix: String,
        /// The bridge label the prefix belongs to.
        label: String,
    },
    /// Match an event by the prefix of its kind.
    Event {
        /// The event kind prefix.
        prefix: String,
        /// The bridge label the kind belongs to.
        label: String,
    },
}

/// A message type, and the kind of media it carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaKindRule {
    /// The message type the event states.
    pub message_type: String,
    /// The media kind that type means.
    pub media: crate::record::MediaType,
}

/// The bridge a record reports, from a label the rules produced.
pub(crate) fn bridge_named(label: &str) -> Bridge {
    Bridge::Bridged {
        label: label.to_owned(),
    }
}
