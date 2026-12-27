//! Shell-style pattern matching, as Python's `fnmatch` does it.
//!
//! `CompositeKey.matches` (models.py L101-111) calls `fnmatch.fnmatch`, which translates a pattern
//! to a regular expression and matches it. There is no glob crate here on purpose: the rule is
//! four token kinds, and a dependency would bring a different set of edge cases with it.
//!
//! What the reference's translated pattern means, measured against `fnmatch` itself:
//!
//! - `*` matches any sequence of characters, empty included, and crosses every boundary including
//!   a newline (`fnmatch.translate` wraps the pattern in a dot-all group).
//! - `?` matches exactly one character, a newline included.
//! - `[abc]`, `[a-z]` match one character from the set; a leading `!` negates the set. A `^` is
//!   *not* a negation marker, it is a member: `fnmatch("ac", "a[^b]")` is false.
//! - `]` immediately after `[` or `[!` is a literal member, and `-` at either end of the set is a
//!   literal: `[]]` matches `]` and `[x-]` matches `-`.
//! - An unclosed `[` is a literal `[`.
//! - Everything else, including `\`, is a literal.

/// One element of a pattern, matching either any run of characters, any single character, a set of
/// characters, or itself.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Star,
    Any,
    Set {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
    Literal(char),
}

impl Token {
    fn matches(&self, character: char) -> bool {
        match self {
            Self::Star | Self::Any => true,
            Self::Set { negated, ranges } => {
                let member = ranges
                    .iter()
                    .any(|(low, high)| *low <= character && character <= *high);
                member != *negated
            }
            Self::Literal(expected) => *expected == character,
        }
    }
}

/// Whether `text` matches `pattern`.
#[must_use]
pub fn matches(pattern: &str, text: &str) -> bool {
    let tokens = tokenize(pattern);
    let characters: Vec<char> = text.chars().collect();
    let mut token_index = 0usize;
    let mut text_index = 0usize;
    // Where to resume if the tokens after the last `*` stop matching: the token after the star, and
    // the text position the star's match currently ends at.
    let mut backtrack: Option<(usize, usize)> = None;

    while let Some(&character) = characters.get(text_index) {
        let mut advanced = false;
        match tokens.get(token_index) {
            Some(Token::Star) => {
                backtrack = Some((token_index + 1, text_index));
                token_index += 1;
                advanced = true;
            }
            Some(token) if token.matches(character) => {
                token_index += 1;
                text_index += 1;
                advanced = true;
            }
            _ => {}
        }
        if advanced {
            continue;
        }
        match backtrack {
            Some((resume_token, resume_text)) => {
                token_index = resume_token;
                text_index = resume_text + 1;
                backtrack = Some((resume_token, resume_text + 1));
            }
            None => return false,
        }
    }

    // Trailing stars match nothing, which is a match.
    while matches!(tokens.get(token_index), Some(Token::Star)) {
        token_index += 1;
    }
    token_index == tokens.len()
}

fn tokenize(pattern: &str) -> Vec<Token> {
    let characters: Vec<char> = pattern.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0usize;
    while let Some(&character) = characters.get(index) {
        match character {
            '*' => {
                tokens.push(Token::Star);
                index += 1;
            }
            '?' => {
                tokens.push(Token::Any);
                index += 1;
            }
            '[' => match read_set(&characters, index) {
                Some((token, next)) => {
                    tokens.push(token);
                    index = next;
                }
                None => {
                    tokens.push(Token::Literal('['));
                    index += 1;
                }
            },
            other => {
                tokens.push(Token::Literal(other));
                index += 1;
            }
        }
    }
    tokens
}

/// Read a character set starting at the `[` at `start`, returning the token and the index after the
/// closing `]`, or `None` when the set never closes.
fn read_set(characters: &[char], start: usize) -> Option<(Token, usize)> {
    let mut index = start + 1;
    let negated = characters.get(index) == Some(&'!');
    if negated {
        index += 1;
    }
    // A `]` in the first position is a member, not the end of the set.
    if characters.get(index) == Some(&']') {
        index += 1;
    }
    let members_start = index;
    let mut end = None;
    while let Some(&character) = characters.get(index) {
        if character == ']' {
            end = Some(index);
            break;
        }
        index += 1;
    }
    let end = end?;
    let members: Vec<char> = match characters.get(members_start..end) {
        Some(slice) => slice.to_vec(),
        None => Vec::new(),
    };
    Some((
        Token::Set {
            negated,
            ranges: ranges(&members),
        },
        end + 1,
    ))
}

/// Turn the members of a set into inclusive ranges: `a-z` is a range, and a `-` with no character
/// on either side is a member.
fn ranges(members: &[char]) -> Vec<(char, char)> {
    let mut pairs = Vec::new();
    let mut index = 0usize;
    while let Some(&character) = members.get(index) {
        match (members.get(index + 1), members.get(index + 2)) {
            (Some(&'-'), Some(&high)) => {
                pairs.push((character, high));
                index += 3;
            }
            _ => {
                pairs.push((character, character));
                index += 1;
            }
        }
    }
    pairs
}
