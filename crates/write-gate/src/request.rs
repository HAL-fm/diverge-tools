//! The question a caller asks: one write, named by the five things a decision needs.

/// A write, as it arrives.
///
/// Nothing here is validated: a request is the caller's claim, and every field of it is checked
/// against the policy by [`Policy::evaluate`](crate::Policy::evaluate). Empty fields are refused
/// rather than treated as a wildcard, so a caller that forgot to fill one in gets a refusal and not
/// a permission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteRequest<'a> {
    /// The principal asking to write.
    pub principal: &'a str,
    /// The grant the caller claims, by id.
    pub grant: &'a str,
    /// The identifier being written, which must sit under a declared family prefix.
    pub identifier: &'a str,
    /// The branch the write routes through.
    pub branch: &'a str,
    /// The path the write lands on.
    pub path: &'a str,
    /// The review token, when the caller carries one.
    ///
    /// Absent is a perfectly ordinary value: it is what a write through an open branch carries, and
    /// what a write through a protected one is refused for lacking.
    pub review_token: Option<&'a str>,
}

impl<'a> WriteRequest<'a> {
    /// A request with no review token.
    #[must_use]
    pub fn new(
        principal: &'a str,
        grant: &'a str,
        identifier: &'a str,
        branch: &'a str,
        path: &'a str,
    ) -> Self {
        Self {
            principal,
            grant,
            identifier,
            branch,
            path,
            review_token: None,
        }
    }

    /// The same request carrying a review token.
    #[must_use]
    pub fn with_review_token(mut self, token: &'a str) -> Self {
        self.review_token = Some(token);
        self
    }
}
