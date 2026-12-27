//! The segment grammar every profile shares, and the whole-token fault ladder.
//!
//! A profile declares its vocabulary (prefixes, dialects, roles); the *shape* of a segment is fixed
//! here, so two profiles that declare different roles cannot also disagree about what a role looks
//! like. The reference took a regular expression per prefix. This crate has no pattern engine and
//! no dependency, so the shape is expressed once, as code, and documented as a table:
//!
//! | segment | first character | remaining characters | length |
//! |---|---|---|---|
//! | role | `a`-`z` | `a`-`z`, `0`-`9`, `.`, `_`, `-` | 1 to [`Grammar::max_segment_len`] |
//! | dialect | `a`-`z` | `a`-`z`, `0`-`9`, `.`, `_`, `-` | 1 to [`Grammar::max_segment_len`] |
//! | id | `a`-`z`, `0`-`9` | `a`-`z`, `0`-`9`, `.`, `_`, `-` | 1 to [`Grammar::max_segment_len`] |
//!
//! A separator character (`.`, `_`, `-`) may not end a segment and may not repeat, so a segment is a
//! run of dot-, underscore- or dash-joined words rather than punctuation soup. Case is exact: `A1` is
//! not `a1`, because a classifier that folds case cannot report what it was given.
//!
//! The ladder that runs before any of this is [`crate::Profile::classify`]'s: an empty token, then a
//! control character, then a non-ASCII character, then a token over [`Grammar::max_token_len`], and
//! only then the structure. That order is the sibling crate's order, and the reason is the same: a
//! value whose bytes are not printable is not a name, and reporting "malformed segment" for a token
//! that carries a newline hides the fault that matters.

/// Which kind of segment is being checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The dialect segment, when the prefix declares a vocabulary.
    Dialect,
    /// The role segment.
    Role,
    /// The id segment.
    Id,
}

impl Kind {
    /// The kind's name, for a message a reader has to act on.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dialect => "dialect",
            Self::Role => "role",
            Self::Id => "id",
        }
    }

    /// Whether the segment may start with a digit.
    const fn allows_leading_digit(self) -> bool {
        matches!(self, Self::Id)
    }
}

/// The shape every profile shares: a separator, and two bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grammar {
    separator: char,
    max_segment_len: usize,
    max_token_len: usize,
}

impl Grammar {
    /// The default shape: `:` between segments, 64 characters per segment, 512 per token.
    #[must_use]
    pub const fn colon() -> Self {
        Self {
            separator: ':',
            max_segment_len: 64,
            max_token_len: 512,
        }
    }

    /// The same shape with other bounds and another separator.
    ///
    /// A profile that changes these is validated when it is built: the separator must be a single
    /// ASCII punctuation character that is not a name character, and both bounds must be at least
    /// one, with the segment bound no larger than the token bound.
    #[must_use]
    pub const fn with_bounds(
        separator: char,
        max_segment_len: usize,
        max_token_len: usize,
    ) -> Self {
        Self {
            separator,
            max_segment_len,
            max_token_len,
        }
    }

    /// The character between segments, which is also the character a prefix ends with.
    #[must_use]
    pub const fn separator(self) -> char {
        self.separator
    }

    /// The longest a single segment may be.
    #[must_use]
    pub const fn max_segment_len(self) -> usize {
        self.max_segment_len
    }

    /// The longest a whole token may be.
    #[must_use]
    pub const fn max_token_len(self) -> usize {
        self.max_token_len
    }

    /// Why these numbers cannot describe a grammar, if they cannot.
    #[must_use]
    pub fn fault(self) -> Option<&'static str> {
        if self.separator.is_ascii_alphanumeric() {
            return Some("the separator must not be a letter or a digit");
        }
        if !self.separator.is_ascii() {
            return Some("the separator must be ASCII");
        }
        if self.max_segment_len == 0 {
            return Some("a segment bound of zero admits no segment");
        }
        if self.max_token_len < self.max_segment_len {
            return Some("the token bound is smaller than the segment bound");
        }
        None
    }

    /// Why a segment does not match its kind's grammar, if it does not.
    ///
    /// The message names the segment, the character and the byte offset, because the caller's next
    /// action is to fix that character.
    #[must_use]
    pub fn segment_fault(self, segment: &str, kind: Kind) -> Option<String> {
        if segment.is_empty() {
            return Some(format!(
                "the {} segment is empty; every segment carries at least one character",
                kind.as_str()
            ));
        }
        if segment.chars().count() > self.max_segment_len {
            return Some(format!(
                "the {} segment {} is {} characters; the bound is {}",
                kind.as_str(),
                segment,
                segment.chars().count(),
                self.max_segment_len
            ));
        }
        let mut characters = segment.char_indices();
        if let Some((offset, first)) = characters.next() {
            let acceptable = first.is_ascii_lowercase()
                || (kind.allows_leading_digit() && first.is_ascii_digit());
            if !acceptable {
                return Some(format!(
                    "the {} segment {} starts with {first:?} at byte {offset}; it must start with {}",
                    kind.as_str(),
                    segment,
                    if kind.allows_leading_digit() {
                        "a lowercase letter or a digit"
                    } else {
                        "a lowercase letter"
                    }
                ));
            }
        }
        let mut previous_is_separator = false;
        let mut last_offset = 0;
        for (offset, character) in characters {
            if !is_name_character(character) {
                return Some(format!(
                    "the {} segment {} carries {character:?} at byte {offset}; allowed characters \
                     are lowercase letters, digits, '.', '_' and '-'",
                    kind.as_str(),
                    segment
                ));
            }
            let is_separator = is_separator_character(character);
            if is_separator && previous_is_separator {
                return Some(format!(
                    "the {} segment {} carries two separators in a row at byte {offset}; a segment \
                     joins words, it does not decorate them",
                    kind.as_str(),
                    segment
                ));
            }
            previous_is_separator = is_separator;
            last_offset = offset;
        }
        if previous_is_separator {
            return Some(format!(
                "the {} segment {} ends with a separator at byte {last_offset}; a segment may not \
                 end with '.', '_' or '-'",
                kind.as_str(),
                segment
            ));
        }
        None
    }
}

impl Default for Grammar {
    fn default() -> Self {
        Self::colon()
    }
}

/// Whether a character may appear inside a segment, at any position but the last.
const fn is_name_character(character: char) -> bool {
    if character.is_ascii_lowercase() || character.is_ascii_digit() {
        return true;
    }
    matches!(character, '.' | '_' | '-')
}

/// Whether a character is a separator a segment may not end with.
const fn is_separator_character(character: char) -> bool {
    matches!(character, '.' | '_' | '-')
}

/// The byte offset of the first ASCII control character in `token`, when it carries one.
#[must_use]
pub fn first_control(token: &str) -> Option<usize> {
    token
        .char_indices()
        .find(|(_, character)| character.is_ascii_control())
        .map(|(offset, _)| offset)
}

/// The byte offset of the first non-ASCII character in `token`, when it carries one.
#[must_use]
pub fn first_non_ascii(token: &str) -> Option<usize> {
    token
        .char_indices()
        .find(|(_, character)| !character.is_ascii())
        .map(|(offset, _)| offset)
}

/// Whether a value is shaped like a bare slug: a name segment that carries no prefix at all.
///
/// The reference used this to tell "this field holds a slug, which nothing outside its own repository
/// can resolve" apart from "this field holds something that looks like an identifier but is not one".
/// The two are different mistakes with different fixes, so they keep different codes.
#[must_use]
pub fn is_bare_slug(value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    let grammar = Grammar::colon();
    grammar.segment_fault(value, Kind::Role).is_none() && value.chars().any(is_separator_character)
}
