//! The failed attempt: what was sent, what came back, and whether repeating it is safe.
//!
//! The reference's `should_retry` took a status *and* an exception and treated either one as a
//! reason to repeat. That independence is kept: an attempt carries both, either may qualify, and a
//! `404` that arrived beside a connect error is repeated because the error alone is transient.
//!
//! The error is a caller-supplied [`ErrorKind`] rather than the caller's exception type, because
//! this crate does not import a client and must not guess what a client's error means. The mapping
//! from the reference's exception families is in [`ErrorKind`].

use std::fmt;

/// HTTP statuses worth trying again. Everything else is a verdict, not a wobble.
pub const RETRYABLE_STATUS: [u16; 5] = [429, 500, 502, 503, 504];

/// Methods that are safe to repeat by definition.
pub const IDEMPOTENT_METHODS: [&str; 6] = ["GET", "HEAD", "OPTIONS", "PUT", "DELETE", "TRACE"];

/// Whether a status is one of the probably-transient ones.
///
/// Membership is the whole rule: the crate does not judge whether a status is a real one, and an
/// unknown status is simply not retryable.
#[must_use]
pub fn is_retryable_status(status: u16) -> bool {
    RETRYABLE_STATUS.contains(&status)
}

/// The request method, as the caller wrote it.
///
/// A required argument rather than an optional one: the reference's `method=None` reached
/// `None.upper()` and raised `AttributeError` when the earlier checks passed, and returned `False`
/// when they did not, so the same missing value was a crash or a verdict depending on the outcome.
/// Here there is no absent method to pass.
///
/// Comparison is ASCII case-insensitive, which is the reference's upper-case membership for every
/// ASCII spelling: `get` is `GET`, and `POST ` with a trailing space is not `POST` and is therefore
/// treated as a method that is not idempotent by definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Method<'a>(&'a str);

impl<'a> Method<'a> {
    /// The method named by `name`, exactly as written (no trimming, no case folding).
    #[must_use]
    pub const fn new(name: &'a str) -> Self {
        Self(name)
    }

    /// The method as the caller wrote it.
    #[must_use]
    pub const fn as_str(self) -> &'a str {
        self.0
    }

    /// Whether repeating this method is safe by definition.
    ///
    /// An empty or unrecognised spelling is not idempotent; the reference treated every spelling
    /// outside its six-method set the same way, so `""` and `"POST "` both depended on the caller's
    /// declaration.
    #[must_use]
    pub fn is_idempotent(self) -> bool {
        IDEMPOTENT_METHODS
            .iter()
            .any(|known| self.0.eq_ignore_ascii_case(known))
    }
}

impl fmt::Display for Method<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// The family a transport failure belongs to, as the caller's client classifies it.
///
/// This is the seam for status-to-error translation: the crate never sees an exception, only the
/// family the caller puts it in. The reference drew its transient set from three exception
/// families, and the variants below mirror them:
///
/// | variant | the reference's family | repeated |
/// |---|---|---|
/// | [`ConnectTimeout`](Self::ConnectTimeout), [`ReadTimeout`](Self::ReadTimeout), [`WriteTimeout`](Self::WriteTimeout), [`PoolTimeout`](Self::PoolTimeout) | the client's timeout family | yes |
/// | [`Connect`](Self::Connect), [`Read`](Self::Read), [`Write`](Self::Write), [`Close`](Self::Close) | the client's network error family | yes |
/// | [`RemoteProtocol`](Self::RemoteProtocol) | the client's remote protocol error | yes |
/// | [`LocalProtocol`](Self::LocalProtocol) | the client's local protocol error | no |
/// | [`UnsupportedProtocol`](Self::UnsupportedProtocol) | an unsupported protocol | no |
/// | [`TooManyRedirects`](Self::TooManyRedirects) | too many redirects | no |
/// | [`Decoding`](Self::Decoding) | a decoding error | no |
/// | [`Proxy`](Self::Proxy) | a proxy error | no |
/// | [`Other`](Self::Other) | anything else, including a plain exception, a language-level timeout and a language-level connection error | no |
///
/// A caller whose client has no proxy or redirect error of its own maps that failure to
/// [`Other`](Self::Other) and gets the reference's answer, which was to leave it alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ErrorKind {
    /// The connection was not established in time.
    ConnectTimeout,
    /// The response was not read in time.
    ReadTimeout,
    /// The request was not written in time.
    WriteTimeout,
    /// No connection was free from the pool in time.
    PoolTimeout,
    /// The connection could not be established.
    Connect,
    /// The response could not be read.
    Read,
    /// The request could not be written.
    Write,
    /// The connection failed while it was being closed.
    Close,
    /// The peer broke the protocol conversation.
    RemoteProtocol,
    /// This side broke the protocol conversation.
    LocalProtocol,
    /// The protocol is not supported at all.
    UnsupportedProtocol,
    /// The redirect limit was reached.
    TooManyRedirects,
    /// A response body could not be decoded.
    Decoding,
    /// A proxy refused or failed.
    Proxy,
    /// Anything the caller's client does not classify.
    Other,
}

impl ErrorKind {
    /// Whether this kind of failure is probably transient.
    ///
    /// The nine transient kinds are the reference's three families: timeouts, network errors and
    /// remote protocol errors. A local protocol error, an unsupported protocol, a redirect limit, a
    /// decoding error, a proxy error and anything unclassified are the caller's problem or a
    /// verdict, and repeating them repeats the fault.
    #[must_use]
    pub const fn is_transient(self) -> bool {
        matches!(
            self,
            Self::ConnectTimeout
                | Self::ReadTimeout
                | Self::WriteTimeout
                | Self::PoolTimeout
                | Self::Connect
                | Self::Read
                | Self::Write
                | Self::Close
                | Self::RemoteProtocol
        )
    }
}

/// One failed attempt, as the caller observed it.
///
/// The attempt number, the method and the declared idempotency are construction arguments; a status
/// and an error kind are added when the attempt produced one. An attempt number below one is
/// refused at construction, so the policy is never asked to decide about attempt 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attempt<'a> {
    number: u32,
    method: Method<'a>,
    idempotent: bool,
    status: Option<u16>,
    error: Option<ErrorKind>,
}

impl<'a> Attempt<'a> {
    /// Attempt `number` of `method`, 1-based, with neither a status nor an error yet.
    ///
    /// # Errors
    ///
    /// [`Refusal::AttemptNotOneBased`] when `number` is 0.
    pub fn new(number: u32, method: Method<'a>) -> Result<Self, crate::Refusal> {
        if number == 0 {
            return Err(crate::Refusal::AttemptNotOneBased { attempt: number });
        }
        Ok(Self {
            number,
            method,
            idempotent: false,
            status: None,
            error: None,
        })
    }

    /// The same attempt with the response status it produced, if it produced one.
    #[must_use]
    pub const fn with_status(mut self, status: u16) -> Self {
        self.status = Some(status);
        self
    }

    /// The same attempt with the error family it failed in, if it failed before a response.
    #[must_use]
    pub const fn with_error(mut self, error: ErrorKind) -> Self {
        self.error = Some(error);
        self
    }

    /// The same attempt, with the caller declaring its effect safe to repeat.
    ///
    /// This flag is the only thing that lets a method outside [`IDEMPOTENT_METHODS`] be repeated.
    /// There is no idempotency key parameter: the reference's docstring promised one and nothing
    /// read it, so a key would have been a promise the code did not keep.
    #[must_use]
    pub const fn declared_idempotent(mut self) -> Self {
        self.idempotent = true;
        self
    }

    /// The attempt number, 1-based.
    #[must_use]
    pub const fn number(&self) -> u32 {
        self.number
    }

    /// The method that was sent.
    #[must_use]
    pub const fn method(&self) -> Method<'a> {
        self.method
    }

    /// The response status, when a response arrived.
    #[must_use]
    pub const fn status(&self) -> Option<u16> {
        self.status
    }

    /// The error family, when the attempt failed before a response.
    #[must_use]
    pub const fn error(&self) -> Option<ErrorKind> {
        self.error
    }

    /// Whether the caller declared this attempt's effect safe to repeat.
    #[must_use]
    pub const fn is_declared_idempotent(&self) -> bool {
        self.idempotent
    }

    /// Whether the outcome is probably transient.
    ///
    /// A retryable status or a transient error kind qualifies; either alone is enough, and neither
    /// is needed when the other is present.
    #[must_use]
    pub fn is_transient(&self) -> bool {
        self.status.is_some_and(is_retryable_status)
            || self.error.is_some_and(ErrorKind::is_transient)
    }
}
