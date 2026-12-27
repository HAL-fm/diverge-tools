//! Shared fixtures for the vector tests.
//!
//! # Shape note on names
//!
//! The reference vectors were taken from one deployment's traffic, so several of them carried
//! third-party names: scanner user agents, a namespace in the auth alternation that belongs to a
//! messaging product, and a path in the sensitive list that names a search server. None of those
//! names appear here. Each is replaced by a neutral entry of the same shape -- `scan-agent` and
//! `probe-bot` for scanner agents, `svc/client/.../login` for the versioned session path, and
//! `search/` for the trailing-slash sensitive prefix -- and the property pinned is the shape, not
//! the literal: a user agent containing a configured name, case-insensitively and anywhere in the
//! string, is tooling; a sensitive prefix ending in `/` matches with the slash and not without it.
//!
//! Every list below is supplied by the caller (a test, standing in for an operator), which is how
//! the crate is meant to be used: the crate itself ships no product name.

#![allow(dead_code)]

use request_template_classify::{AuthRule, Class, Reason, Rules, Verdict};

/// The lists these vectors are pinned against, of the same shape as the reference's.
pub fn rules() -> Rules {
    Rules::empty()
        .with_own_automation("/svc/internal/ping")
        .with_scanner("scan-agent")
        .with_scanner("probe-bot")
        .with_sensitive_prefix(".env")
        .with_sensitive_prefix("console")
        .with_sensitive_prefix("search/")
        .with_sensitive_suffix(".php")
        .with_sensitive_suffix(".zip")
        .with_sensitive_suffix(".bak")
        .with_auth(AuthRule::prefix("login"))
        .with_auth(AuthRule::prefix("signin"))
        .with_auth(AuthRule::prefix("sign-in"))
        .with_auth(AuthRule::prefix("auth"))
        .with_auth(AuthRule::prefix("sso"))
        .with_auth(AuthRule::prefix("oauth"))
        .with_auth(AuthRule::segment("admin"))
        .with_auth(AuthRule::nested("svc/client", "login"))
}

/// A verdict, spelled out.
pub fn verdict(class: Class, reason: Reason, hundredths: u16) -> Verdict {
    let confidence = request_template_classify::Confidence::from_hundredths(hundredths)
        .expect("a confidence at or below one");
    Verdict::new(class, reason, confidence)
}
