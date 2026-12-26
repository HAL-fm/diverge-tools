//! References: what a document may point at, and the two ways a pointer leaves its own ground.
//!
//! A reference is a link target, wherever the document writes one: an inline link `[text](target)`,
//! a reference definition `[label]: target`, an autolink `<target>`, or a field the schema declares
//! as [`crate::Kind::Reference`] or [`crate::Kind::ReferenceList`].
//!
//! # The declared namespace
//!
//! A [`Namespace`] is a set of prefixes supplied as data. An absolute target - one whose scheme
//! comes before any path separator - must resolve inside one of them, because an identifier from
//! outside the namespace is a document claiming authority over something it does not own. The
//! prefixes are read left to right and a prefix must end at a separator, so `urn:example:docs:` and
//! `urn:example:docs-archive:` cannot be confused for one another.
//!
//! A fragment (`#anchor`) and a relative path are not identifiers and are not namespace-checked.
//! They are checked by the second rule instead, which is what makes the two rules cover the whole
//! surface rather than each covering half of it.
//!
//! # The document's own repository
//!
//! A relative target is resolved against the document's own directory, segment by segment. If it
//! walks above the repository root it is [`crate::Error::CrossRepoLink`]: `../../../other/file.md`
//! from `docs/guide/a.md` is not a link to a sibling document, it is a link that reaches outside
//! the tree the gate was pointed at, and it is the way one repository quietly acquires authority
//! over another. A root-relative target (`/docs/a.md`) is resolved from the root and is refused by
//! the same rule when its `..` segments walk above it.
//!
//! # Code is not a link
//!
//! Fenced blocks and inline code spans are masked before anything is scanned, so a document that
//! shows a link in an example is not refused for the example. Masking only blanks the code; it
//! never removes it, so every offset still points at the same byte of the original document and a
//! refusal names the line the author wrote.

use std::fmt;

use crate::Error;

/// A declared namespace: the prefixes a reference may resolve inside.
///
/// The set is not empty (a namespace with no prefix would accept nothing and refuse everything, so
/// it is refused at construction instead) and it is not a pattern: a target resolves inside a
/// prefix when the prefix is a literal leading substring of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Namespace {
    prefixes: Vec<String>,
}

impl Namespace {
    /// A namespace over these prefixes.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidNamespace`] when there is no prefix, when a prefix is empty, carries
    /// whitespace, is declared twice, or does not end at a separator (`:`, `/`, `#`, `=`, `?` or
    /// `&`) so that its boundary would be ambiguous.
    pub fn new<I, S>(prefixes: I) -> Result<Self, Error>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut resolved: Vec<String> = Vec::new();
        for prefix in prefixes {
            let prefix = prefix.into();
            if prefix.is_empty() || prefix.trim() != prefix {
                return Err(Error::InvalidNamespace {
                    detail: format!(
                        "{prefix:?} is not a prefix: a prefix is non-empty with no surrounding \
                         whitespace"
                    ),
                });
            }
            if prefix
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
            {
                return Err(Error::InvalidNamespace {
                    detail: format!(
                        "{prefix:?} carries whitespace or a control character, so it cannot appear \
                         in a reference"
                    ),
                });
            }
            if !matches!(
                prefix.chars().last(),
                Some(':' | '/' | '#' | '=' | '?' | '&')
            ) {
                return Err(Error::InvalidNamespace {
                    detail: format!(
                        "{prefix:?} does not end at a separator (`:`, `/`, `#`, `=`, `?` or `&`), \
                         so the boundary of the namespace would be ambiguous"
                    ),
                });
            }
            if resolved.contains(&prefix) {
                return Err(Error::InvalidNamespace {
                    detail: format!("prefix {prefix:?} is declared twice"),
                });
            }
            resolved.push(prefix);
        }
        if resolved.is_empty() {
            return Err(Error::InvalidNamespace {
                detail: "a namespace declares no prefix, so nothing could resolve inside it"
                    .to_owned(),
            });
        }
        Ok(Self { prefixes: resolved })
    }

    /// A namespace over one prefix.
    ///
    /// # Errors
    ///
    /// As [`Namespace::new`].
    pub fn single(prefix: impl Into<String>) -> Result<Self, Error> {
        Self::new([prefix])
    }

    /// The prefixes, in the order they were declared.
    #[must_use]
    pub fn prefixes(&self) -> &[String] {
        &self.prefixes
    }

    /// How many prefixes the namespace declares.
    #[must_use]
    pub fn len(&self) -> usize {
        self.prefixes.len()
    }

    /// Whether the namespace declares nothing. Always false: [`Namespace::new`] refuses that.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.prefixes.is_empty()
    }

    /// The prefix a target resolves inside, when one of them is a leading substring of it.
    ///
    /// A target that is exactly a prefix resolves to nothing at all, and answers `None`.
    #[must_use]
    pub fn prefix_for<'a>(&'a self, target: &str) -> Option<&'a str> {
        self.prefixes
            .iter()
            .find(|prefix| target.len() > prefix.len() && target.starts_with(prefix.as_str()))
            .map(String::as_str)
    }

    /// Whether a target resolves inside this namespace.
    #[must_use]
    pub fn accepts(&self, target: &str) -> bool {
        self.prefix_for(target).is_some()
    }
}

/// Where a document sits, so a relative reference can be resolved against it.
///
/// The path is repository-relative, POSIX, and names a file: `docs/guide/a.md`. It is supplied by
/// the caller, because a document's location is not in the document - a file that could name its
/// own path could name a path that keeps its links inside a boundary it does not belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    path: String,
    segments: Vec<String>,
}

impl Location {
    /// The location of a document at a repository-relative path.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidLocation`] when the path is empty, starts or ends with `/`, names a
    /// directory, carries an empty, `.` or `..` segment, or is not printable ASCII without spaces.
    pub fn new(path: impl Into<String>) -> Result<Self, Error> {
        let path = path.into();
        if path.is_empty() {
            return Err(Error::InvalidLocation {
                detail: "a document location is the repository-relative path of the document, and \
                         this one is empty"
                    .to_owned(),
            });
        }
        if path.starts_with('/') {
            return Err(Error::InvalidLocation {
                detail: format!(
                    "{path:?} starts with `/`; a document location is relative to the repository \
                     root"
                ),
            });
        }
        if path.ends_with('/') {
            return Err(Error::InvalidLocation {
                detail: format!("{path:?} names a directory; a document location names a file"),
            });
        }
        let mut segments: Vec<String> = Vec::new();
        for segment in path.split('/') {
            if segment.is_empty() {
                return Err(Error::InvalidLocation {
                    detail: format!("{path:?} carries an empty path segment"),
                });
            }
            if segment == "." || segment == ".." {
                return Err(Error::InvalidLocation {
                    detail: format!(
                        "{path:?} carries a `.{segment}` segment; a document location is already \
                         resolved"
                    ),
                });
            }
            if !segment.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
                return Err(Error::InvalidLocation {
                    detail: format!(
                        "{path:?} is not printable ASCII without spaces, so it cannot be matched \
                         against a link target"
                    ),
                });
            }
            segments.push(segment.to_owned());
        }
        Ok(Self { path, segments })
    }

    /// The path this location was built from.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The path's segments, file name last.
    #[must_use]
    pub fn segments(&self) -> &[String] {
        &self.segments
    }

    /// The directory the document sits in.
    #[must_use]
    pub fn directory(&self) -> &[String] {
        let files = self.segments.len().saturating_sub(1);
        &self.segments[..files]
    }

    /// Whether a relative or root-relative target stays inside the repository.
    ///
    /// A target whose `..` segments walk above the root answers `false`, which is the whole of what
    /// this crate means by a cross-repository link. The target is percent-decoded first, so an encoded
    /// `..` is a parent step like any other rather than a token the comparison never looks inside.
    #[must_use]
    pub fn contains(&self, target: &str) -> bool {
        self.resolve(target).is_some()
    }

    /// Resolve a target to the segments of the path it names, or nothing when it leaves the root.
    fn resolve(&self, target: &str) -> Option<Vec<String>> {
        let decoded = percent_decode(path_of(target))?;
        let mut stack: Vec<String> = if decoded.starts_with('/') {
            Vec::new()
        } else {
            self.directory().to_vec()
        };
        for segment in decoded.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    stack.pop()?;
                }
                other => stack.push(other.to_owned()),
            }
        }
        Some(stack)
    }
}

/// The path part of a target, before any fragment or query.
fn path_of(target: &str) -> &str {
    match target.find(['#', '?']) {
        Some(index) => &target[..index],
        None => target,
    }
}

/// A target's path with its percent escapes decoded once.
///
/// Answers nothing when an escape is malformed, when decoding produces a path separator, a backslash,
/// a `%` or a control character, or when the bytes are not UTF-8. An encoded separator is a second
/// path smuggled past a comparison that only ever sees one, and a `%` that survives decoding is an
/// escape applied twice - both are refused rather than compared in their encoded form.
fn percent_decode(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut decoded: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte != b'%' {
            decoded.push(byte);
            index += 1;
            continue;
        }
        let value = hex(*bytes.get(index + 1)?)? * 16 + hex(*bytes.get(index + 2)?)?;
        if value == b'/' || value == b'\\' || value == b'%' || value < 0x20 || value == 0x7f {
            return None;
        }
        decoded.push(value);
        index += 3;
    }
    String::from_utf8(decoded).ok()
}

/// The value of one hexadecimal digit.
fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Whether a namespaced target's path climbs back out of the prefix it matched.
///
/// The prefix is matched against the target as written, so a target can match a prefix and then name
/// a path outside it. The part after the prefix is decoded and resolved here, and a `..` that would
/// pop past the prefix root is a violation rather than a reference.
fn escapes_prefix(target: &str, namespace: &Namespace) -> bool {
    let Some(prefix) = namespace.prefix_for(target) else {
        return false;
    };
    let Some(decoded) = percent_decode(path_of(&target[prefix.len()..])) else {
        return true;
    };
    let mut depth = 0_usize;
    for segment in decoded.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if depth == 0 {
                    return true;
                }
                depth -= 1;
            }
            _ => depth += 1,
        }
    }
    false
}

/// How a document wrote a reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReferenceKind {
    /// A field the schema declared as a reference.
    Field,
    /// An inline link, `[text](target)`.
    Inline,
    /// A reference definition, `[label]: target`.
    Definition,
    /// An autolink, `<target>`.
    Autolink,
}

impl ReferenceKind {
    /// Every kind.
    pub const ALL: [Self; 4] = [Self::Field, Self::Inline, Self::Definition, Self::Autolink];

    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Field => "field",
            Self::Inline => "inline",
            Self::Definition => "definition",
            Self::Autolink => "autolink",
        }
    }
}

impl fmt::Display for ReferenceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a reference points at, once it has been checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    /// An anchor in the document itself. It cannot leave anything.
    Fragment,
    /// An identifier inside the declared namespace.
    Namespaced,
    /// A path inside the document's own repository.
    InRepository,
}

impl Scope {
    /// Every scope.
    pub const ALL: [Self; 3] = [Self::Fragment, Self::Namespaced, Self::InRepository];

    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fragment => "fragment",
            Self::Namespaced => "namespaced",
            Self::InRepository => "in-repository",
        }
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One checked reference: what it says, how it was written, where it was written, and where it
/// resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// The 1-based document line the reference is on.
    pub line: usize,
    /// The target as the document wrote it, trimmed.
    pub target: String,
    /// How the document wrote it.
    pub kind: ReferenceKind,
    /// Where it resolved.
    pub scope: Scope,
}

impl Reference {
    /// Check one target against the declared namespace and the document's own repository.
    ///
    /// # Errors
    ///
    /// [`Error::EmptyReference`] when the target is empty, [`Error::MalformedLink`] when it is not a
    /// POSIX target, [`Error::NamespaceViolation`] when it is an absolute target outside the
    /// namespace, or [`Error::CrossRepoLink`] when it walks above the repository root.
    pub fn check(
        target: &str,
        kind: ReferenceKind,
        line: usize,
        namespace: &Namespace,
        location: &Location,
    ) -> Result<Self, Error> {
        let target = target.trim();
        if target.is_empty() {
            return Err(Error::EmptyReference { line });
        }
        if target.contains('\\') || target.contains(char::is_control) {
            return Err(Error::MalformedLink {
                line,
                detail: format!("{target:?} is not a POSIX target"),
            });
        }
        // Every target is decoded once before anything compares it, so an encoded `..` is a parent
        // step rather than a token nobody looks inside. A malformed escape, an encoded separator or a
        // `%` that survives decoding is a malformed target, not a target to compare as written.
        if percent_decode(path_of(target)).is_none() {
            return Err(Error::MalformedLink {
                line,
                detail: format!(
                    "{target:?} carries a percent escape that does not decode to a plain path segment"
                ),
            });
        }
        let scope = if target.starts_with('#') {
            Scope::Fragment
        } else if target.starts_with("//") {
            // Protocol-relative: the target starts with an authority, not with a path inside this
            // repository. Resolving it as a path would read `//host/x` as the in-repository path
            // `host/x` and quietly accept a network reference as a local one.
            if !namespace.accepts(target) {
                return Err(Error::NamespaceViolation {
                    line,
                    target: target.to_owned(),
                    declared: namespace.prefixes().join(", "),
                });
            }
            Scope::Namespaced
        } else if scheme_of(target).is_some() {
            if !namespace.accepts(target) {
                return Err(Error::NamespaceViolation {
                    line,
                    target: target.to_owned(),
                    declared: namespace.prefixes().join(", "),
                });
            }
            Scope::Namespaced
        } else if location.contains(target) {
            Scope::InRepository
        } else {
            return Err(Error::CrossRepoLink {
                line,
                target: target.to_owned(),
                location: location.path().to_owned(),
            });
        };
        // A namespaced target can match a prefix and then name a path outside it. The prefix is
        // matched on the target as written, so the path after it is decoded and resolved once more
        // and a climb past the prefix root is refused here rather than resolved by a reader.
        if matches!(scope, Scope::Namespaced) && escapes_prefix(target, namespace) {
            return Err(Error::NamespaceViolation {
                line,
                target: target.to_owned(),
                declared: namespace.prefixes().join(", "),
            });
        }
        Ok(Self {
            line,
            target: target.to_owned(),
            kind,
            scope,
        })
    }
}

/// The scheme of a target, when its colon comes before any path separator.
fn scheme_of(target: &str) -> Option<&str> {
    let colon = target.find(':')?;
    let scheme = &target[..colon];
    let mut bytes = scheme.bytes();
    let first = bytes.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')) {
        return None;
    }
    Some(scheme)
}

/// A reference as it was found, before it was checked.
struct Found {
    offset: usize,
    line: usize,
    target: String,
    kind: ReferenceKind,
}

/// Every reference in a body, checked and sorted by line.
pub(crate) fn scan(
    body: &str,
    body_line: usize,
    namespace: &Namespace,
    location: &Location,
) -> Result<Vec<Reference>, Error> {
    let mut references = Vec::new();
    for raw in raw_references(body, body_line)? {
        references.push(Reference::check(
            &raw.target,
            raw.kind,
            raw.line,
            namespace,
            location,
        )?);
    }
    references.sort_by(|left, right| {
        left.line
            .cmp(&right.line)
            .then_with(|| left.target.cmp(&right.target))
    });
    Ok(references)
}

/// Find every reference in a body, refusing a link whose destination is not closed.
fn raw_references(body: &str, body_line: usize) -> Result<Vec<Found>, Error> {
    let masked = mask(body);
    let starts = line_starts(body);
    // Markup is refused before any reference is read: a tag can carry an href, src or srcset that this
    // crate does not parse, so a body it cannot see inside is a body it cannot clear.
    if let Some((offset, tag)) = raw_html(&masked) {
        return Err(Error::RawHtml {
            line: line_of(&starts, body_line, offset),
            tag,
        });
    }
    let mut found: Vec<Found> = Vec::new();
    let mut consumed: Vec<(usize, usize)> = Vec::new();
    let mut index = 0;
    while let Some(relative) = masked[index..].find("](") {
        let open = index + relative;
        let (target, end) = inline(&masked, body, open, &starts, body_line)?;
        found.push(Found {
            offset: open,
            line: line_of(&starts, body_line, open),
            target,
            kind: ReferenceKind::Inline,
        });
        consumed.push((open, end));
        index = end;
    }
    let mut index = 0;
    while let Some(relative) = masked[index..].find('<') {
        let open = index + relative;
        index = open + 1;
        if consumed
            .iter()
            .any(|(start, end)| open >= *start && open < *end)
        {
            continue;
        }
        let Some(close) = masked[open + 1..].find('>') else {
            continue;
        };
        let target = &body[open + 1..open + 1 + close];
        if target.is_empty()
            || target.chars().any(char::is_whitespace)
            || scheme_of(target).is_none()
        {
            continue;
        }
        found.push(Found {
            offset: open,
            line: line_of(&starts, body_line, open),
            target: target.to_owned(),
            kind: ReferenceKind::Autolink,
        });
    }
    let mut offset = 0;
    for line in body.split('\n') {
        let end = offset + line.len();
        if let Some((column, target)) = definition(&masked[offset..end], line) {
            found.push(Found {
                offset: offset + column,
                line: line_of(&starts, body_line, offset + column),
                target,
                kind: ReferenceKind::Definition,
            });
        }
        offset = end + 1;
    }
    found.sort_by_key(|reference| reference.offset);
    Ok(found)
}

/// The byte offset each line of a body starts at.
fn line_starts(body: &str) -> Vec<usize> {
    let mut starts = vec![0_usize];
    for (index, byte) in body.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    starts
}

/// The 1-based document line a byte offset falls on.
fn line_of(starts: &[usize], body_line: usize, offset: usize) -> usize {
    body_line
        + starts
            .partition_point(|start| *start <= offset)
            .saturating_sub(1)
}

/// Parse an inline link's destination, returning it and the offset just after the `)`.
fn inline(
    masked: &str,
    body: &str,
    open: usize,
    starts: &[usize],
    body_line: usize,
) -> Result<(String, usize), Error> {
    let bytes = masked.as_bytes();
    let broken = || Error::MalformedLink {
        line: line_of(starts, body_line, open),
        detail: "a link's destination is not closed by `)`".to_owned(),
    };
    let mut cursor = open + 2;
    while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
        cursor += 1;
    }
    if cursor >= bytes.len() {
        return Err(broken());
    }
    let (target, mut end) = if bytes[cursor] == b'<' {
        let Some(close) = masked[cursor + 1..].find('>') else {
            return Err(broken());
        };
        (
            body[cursor + 1..cursor + 1 + close].to_owned(),
            cursor + 2 + close,
        )
    } else {
        let start = cursor;
        let mut depth = 0_usize;
        while cursor < bytes.len() {
            match bytes[cursor] {
                b'(' => {
                    depth += 1;
                    cursor += 1;
                }
                b')' if depth == 0 => break,
                b')' => {
                    depth -= 1;
                    cursor += 1;
                }
                byte if byte.is_ascii_whitespace() => break,
                _ => cursor += 1,
            }
        }
        (body[start..cursor].to_owned(), cursor)
    };
    while bytes.get(end).is_some_and(u8::is_ascii_whitespace) {
        end += 1;
    }
    if bytes
        .get(end)
        .is_some_and(|byte| matches!(byte, b'"' | b'\'' | b'('))
    {
        let close = if bytes[end] == b'(' { b')' } else { bytes[end] };
        let Some(relative) = masked[end + 1..].find(char::from(close)) else {
            return Err(broken());
        };
        end = end + 2 + relative;
        while bytes.get(end).is_some_and(u8::is_ascii_whitespace) {
            end += 1;
        }
    }
    if bytes.get(end) != Some(&b')') {
        return Err(broken());
    }
    Ok((target.trim().to_owned(), end + 1))
}

/// Parse a reference definition at the start of a line, returning its column and its destination.
///
/// A definition is still a definition when it sits inside a block quote or a list item, so the marker
/// in front of it is stepped over rather than read as "not a definition". Skipping those lines left a
/// reference this gate never saw, which is worse than never having scanned at all.
fn definition(masked: &str, original: &str) -> Option<(usize, String)> {
    let column = block_prefix(masked);
    let rest = masked.get(column..)?.strip_prefix('[')?;
    let close = rest.find("]:")?;
    if close == 0 {
        return None;
    }
    let after = column + 1 + close + 2;
    Some((column, destination(&original[after..])))
}

/// The byte length of the block quote and list markers a line opens with.
fn block_prefix(line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut index = 0;
    loop {
        while bytes
            .get(index)
            .is_some_and(|byte| *byte == b' ' || *byte == b'\t')
        {
            index += 1;
        }
        if bytes.get(index) == Some(&b'>') {
            index += 1;
            continue;
        }
        match list_marker(&line[index..]) {
            Some(width) => index += width,
            None => return index,
        }
    }
}

/// The byte length of the list marker at the start of `rest`, when it opens one.
///
/// A marker may be followed by a space or a tab, and both open a list item: reading only the space
/// left `-\t[r]: x` looking like a paragraph, so the definition behind it was never scanned.
fn list_marker(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let first = *bytes.first()?;
    if matches!(first, b'-' | b'*' | b'+') {
        return bytes
            .get(1)
            .is_some_and(|byte| is_marker_space(*byte))
            .then_some(2);
    }
    if !first.is_ascii_digit() {
        return None;
    }
    let digits = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let delimiter = *bytes.get(digits)?;
    if !matches!(delimiter, b'.' | b')') {
        return None;
    }
    bytes
        .get(digits + 1)
        .is_some_and(|byte| is_marker_space(*byte))
        .then_some(digits + 2)
}

/// Whether a byte separates a list marker from its content.
fn is_marker_space(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

/// The destination part of a definition: `<...>`, or up to the first whitespace.
fn destination(text: &str) -> String {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix('<') {
        return match rest.find('>') {
            Some(end) => rest[..end].to_owned(),
            None => String::new(),
        };
    }
    match text.split_whitespace().next() {
        Some(first) => first.to_owned(),
        None => String::new(),
    }
}

/// A copy of the body with fenced blocks and inline code spans blanked out, same byte length.
fn mask(body: &str) -> String {
    let mut masked = body.as_bytes().to_vec();
    let mut offset = 0_usize;
    let mut fence: Option<(u8, usize)> = None;
    for line in body.split('\n') {
        let start = offset;
        let end = offset + line.len();
        offset = end + 1;
        let trimmed = line.trim_start_matches([' ', '\t']);
        // Only a fence indented by at most three columns opens one; past that the line is indented
        // code, and honouring it as a fence would blank everything after it.
        let marker = if indentation(line) <= 3 {
            fence_span(trimmed)
        } else {
            None
        };
        match (fence, marker) {
            (Some((character, width)), Some((candidate, count)))
                if candidate == character && count >= width =>
            {
                masked[start..end].fill(b' ');
                fence = None;
            }
            (Some(_), _) => masked[start..end].fill(b' '),
            (None, Some(span)) => {
                masked[start..end].fill(b' ');
                fence = Some(span);
            }
            (None, None) => mask_code_spans(&mut masked, line.as_bytes(), start),
        }
    }
    String::from_utf8_lossy(&masked).into_owned()
}

/// The fence a line opens or closes, when it is a fence line.
///
/// A backtick fence's info string may not itself contain a backtick, so a line that does is not a
/// fence at all - it is text that happens to begin with backticks, and treating it as a fence would
/// blank the following lines and hide every reference in them.
fn fence_span(trimmed: &str) -> Option<(u8, usize)> {
    let bytes = trimmed.as_bytes();
    let first = *bytes.first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let count = bytes.iter().take_while(|byte| **byte == first).count();
    if count < 3 {
        return None;
    }
    if first == b'`' && trimmed[count..].contains('`') {
        return None;
    }
    Some((first, count))
}

/// The indentation width of a line, in columns, counting a tab as four.
///
/// A fence may be indented by up to three columns; further in, the line is an indented code block and
/// opening a fence there would blank the rest of the body on the strength of code text.
fn indentation(line: &str) -> usize {
    let mut width = 0;
    for byte in line.bytes() {
        match byte {
            b' ' => width += 1,
            b'\t' => width += 4,
            _ => break,
        }
        if width > 3 {
            break;
        }
    }
    width
}

/// The first raw HTML tag in a masked body, as its offset and the tag as written.
///
/// An autolink is not a tag: after `<` it has a scheme and a colon, which no tag name is followed by.
/// A tag is `<name`, `</name` or `<name ...>`, and every one of its attributes can hold a reference
/// this crate does not read. Refusing them is the choice made here over documenting markup as out of
/// scope, because an unread reference is one that clears every boundary above while looking like
/// markup rather than a link.
fn raw_html(masked: &str) -> Option<(usize, String)> {
    let bytes = masked.as_bytes();
    let mut index = 0;
    while let Some(relative) = masked[index..].find('<') {
        let open = index + relative;
        index = open + 1;
        let mut cursor = open + 1;
        if bytes.get(cursor) == Some(&b'/') {
            cursor += 1;
        }
        let name_start = cursor;
        while bytes
            .get(cursor)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
        {
            cursor += 1;
        }
        if cursor == name_start {
            continue;
        }
        if !bytes[name_start].is_ascii_alphabetic() {
            continue;
        }
        // A tag name is followed by a delimiter, never by the colon that makes an autolink.
        if !bytes
            .get(cursor)
            .is_some_and(|byte| matches!(*byte, b'>' | b'/' | b' ' | b'\t'))
        {
            continue;
        }
        let Some(close) = masked[cursor..].find('>') else {
            continue;
        };
        let end = cursor + close + 1;
        return Some((open, masked[open..end].to_owned()));
    }
    None
}

/// How many of a byte repeat from a position.
fn run(bytes: &[u8], from: usize, byte: u8) -> usize {
    bytes[from..]
        .iter()
        .take_while(|found| **found == byte)
        .count()
}

/// Blank every inline code span on one line.
fn mask_code_spans(masked: &mut [u8], line: &[u8], start: usize) {
    let mut index = 0;
    while index < line.len() {
        if line[index] != b'`' {
            index += 1;
            continue;
        }
        let width = run(line, index, b'`');
        let mut cursor = index + width;
        let mut close = None;
        while cursor < line.len() {
            if line[cursor] != b'`' {
                cursor += 1;
                continue;
            }
            let other = run(line, cursor, b'`');
            if other == width {
                close = Some(cursor + other);
                break;
            }
            cursor += other;
        }
        match close {
            Some(end) => {
                masked[start + index..start + end].fill(b' ');
                index = end;
            }
            None => break,
        }
    }
}
