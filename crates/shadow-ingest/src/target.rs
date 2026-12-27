//! The watched target, and the one piece of normalisation a handle gets.
//!
//! A target is a record of what the caller asked to watch: who owns it, which payload shape it is
//! watched as, the handle, and the tags and channels a caller files it under. This crate never
//! follows it, subscribes to it or writes to it; the target is a row of caller-owned configuration
//! plus the handle the record author is built from.

use crate::record::Source;
use crate::timestamp::Timestamp;

/// One watched target.
///
/// [`Target::id`] and [`Target::created_at`] are the caller's to supply. The reference minted a
/// random identifier at construction and stamped the wall clock into `created_at`, which made a
/// target unaddressable from outside the process that made it and made every listing's order depend
/// on when it happened to run. Here both arrive as arguments: the id is whatever the caller uses to
/// address its own rows, and the creation time is a fact the caller already has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The caller's identifier for this target. Opaque to this crate, and unique in a
    /// [`crate::Registry`].
    pub id: String,
    /// Which user owns the target. Opaque to this crate: it is compared, never interpreted.
    pub user_id: u64,
    /// The payload shape the target's items arrive in.
    pub platform: Source,
    /// The handle as the caller registered it. [`Target::clean_handle`] is the derived form;
    /// [`crate::Record::target_handle`] is this field unchanged.
    pub handle: String,
    /// A human-facing name for the account, when the caller has one.
    pub display_name: Option<String>,
    /// Where the target's own avatar lives, when the caller has one. Not copied into a record.
    pub avatar_url: Option<String>,
    /// The base location of the payload a caller's fetcher reads, when the caller has one.
    ///
    /// It is the last fallback for a feed item's link, and nothing else. A target with no endpoint
    /// has no invented one.
    pub endpoint_url: Option<String>,
    /// Free-form labels the caller files the target under. Never copied into a record.
    pub tags: Vec<String>,
    /// The channels the caller routes this target's records to. Never copied into a record.
    pub channel_ids: Vec<String>,
    /// When the caller registered the target. The first key of [`crate::Registry::list`]'s order.
    pub created_at: Timestamp,
    /// Whether the target is still watched. [`crate::Registry::list`] returns only active targets.
    pub is_active: bool,
}

impl Target {
    /// The handle as presentation shows it: surrounding whitespace trimmed, and one leading `@`
    /// removed.
    ///
    /// A `name@instance` handle is otherwise unchanged, because the instance is part of the
    /// identity and not a prefix to be stripped. Exactly one `@` is removed, so `@@name` keeps its
    /// second one, and a handle that is nothing but `@` cleans to the empty string. The reference
    /// did the same, and the vectors record its answers beside this crate's.
    ///
    /// This is a display and join form, not the record's identity: [`crate::Record::target_handle`]
    /// carries the registered handle.
    #[must_use]
    pub fn clean_handle(&self) -> String {
        let trimmed = self.handle.trim();
        trimmed.strip_prefix('@').unwrap_or(trimmed).to_owned()
    }

    /// The author a record from this target carries.
    #[must_use]
    pub fn author(&self) -> crate::record::Author {
        let handle = self.clean_handle();
        let stated = self.display_name.as_deref().filter(|name| !name.is_empty());
        crate::record::Author {
            display_name: stated.unwrap_or(&handle).to_owned(),
            handle,
        }
    }
}
