//! What the caller declares, and what an empty declaration means: nothing.
//!
//! Two things in these payloads are facts about one deployment and not about the shape, so they
//! arrive here rather than being compiled in. The reference built every canonical location against
//! a specific public host - one syndication site, one federated instance for the fallback, one
//! record-network app, one feed host - and compared an embed type against one literal identifier.
//! A crate that does that invents a host for a deployment that uses another, which is why a
//! [`Template`] is the caller's and [`Config::empty`] ships none.
//!
//! # Templates
//!
//! A template is a string with two placeholders, `{handle}` and `{id}`. Rendering replaces exactly
//! those two, once, left to right; every other brace is literal text, because a caller's query
//! string or path segment may contain one and this crate will not guess at a second vocabulary. The
//! handle substituted is the target's cleaned handle and the id is the source's own key, so a
//! template `https://social.example/@{handle}/{id}` renders the same location the reference
//! hardcoded, while a template for another deployment renders that one.
//!
//! # An absent template is an absent location
//!
//! With no template and no location in the payload, a record's [`crate::Record::url`] is `None`. It
//! is not the empty string, and it is not a host this crate made up. A caller that wants a link
//! declares the template it wants.

use std::fmt;

/// A location template with `{handle}` and `{id}` placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    raw: String,
}

impl Template {
    /// A template, or [`ConfigError::EmptyTemplate`] when it is empty.
    ///
    /// # Errors
    ///
    /// An empty template cannot render a location, and accepting one would put the empty string
    /// where a caller meant to put a link.
    pub fn parse(raw: &str) -> Result<Self, ConfigError> {
        if raw.is_empty() {
            return Err(ConfigError::EmptyTemplate);
        }
        Ok(Self {
            raw: raw.to_owned(),
        })
    }

    /// The template as it was declared.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// Render the location for one handle and one id.
    ///
    /// One left-to-right pass: a placeholder is replaced by the text it names and the produced text
    /// is never rescanned, so a handle that contains braces cannot inject a second substitution.
    #[must_use]
    pub fn render(&self, handle: &str, id: &str) -> String {
        let mut out = String::with_capacity(self.raw.len() + handle.len() + id.len());
        let mut rest = self.raw.as_str();
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            let tail = &rest[open..];
            if let Some(after) = tail.strip_prefix("{handle}") {
                out.push_str(handle);
                rest = after;
            } else if let Some(after) = tail.strip_prefix("{id}") {
                out.push_str(id);
                rest = after;
            } else {
                out.push('{');
                rest = &tail[1..];
            }
        }
        out.push_str(rest);
        out
    }
}

impl fmt::Display for Template {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.raw)
    }
}

/// A configuration this crate refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigError {
    /// A template was declared empty.
    EmptyTemplate,
}

impl ConfigError {
    /// The stable code: `empty_template`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::EmptyTemplate => "empty_template",
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for ConfigError {}

/// Everything a deployment declares. Every field is optional, and an empty config is a valid one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// The location template for a syndication item that states no location of its own.
    pub syndication_url: Option<Template>,
    /// The location template for a federated status that states no location of its own.
    pub federated_url: Option<Template>,
    /// The location template for a public record, which never states a web location of its own.
    pub public_record_url: Option<Template>,
    /// The location template for a feed item with no link and no target endpoint.
    pub feed_placeholder: Option<Template>,
    /// The embed type a public record must name for its images to be read.
    ///
    /// This is the payload shape's own identifier for "a set of images", and it is the caller's
    /// because it belongs to the shape rather than to this crate. Compared exactly, against the
    /// value the payload states, with no case folding: it is an identifier, not a name. With none
    /// declared, no embed is read and a record's images are absent rather than guessed at.
    pub image_embed_kind: Option<String>,
}

impl Config {
    /// A config that declares nothing.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            syndication_url: None,
            federated_url: None,
            public_record_url: None,
            feed_placeholder: None,
            image_embed_kind: None,
        }
    }

    /// Whether this config declares nothing at all.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.syndication_url.is_none()
            && self.federated_url.is_none()
            && self.public_record_url.is_none()
            && self.feed_placeholder.is_none()
            && self.image_embed_kind.is_none()
    }
}
