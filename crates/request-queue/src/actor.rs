//! Who is calling, and what that identity is allowed to do.
//!
//! The reference reads a token's claims itself and never verifies them
//! (`server.py::_claims`, lines 196-210, and `actor_of`, lines 213-219), so a caller holding a
//! forged or expired token is treated exactly like one holding a checked token. This crate does not
//! read tokens at all: claims arrive as values, and the caller's verifier states whether it checked
//! them. Only [`Caller::Verified`] can be turned into an [`Answerer`] or a [`Speaker`], so an
//! unverified caller cannot answer or send even if it names a client the policy allows. It can
//! still list, because listing is open to anyone.

use crate::policy::{Policy, Rule};
use crate::refusal::Refusal;

/// One claim as a verifier handed it over.
///
/// The variant is the shape, not the value: a claim that was an array, a number or a boolean is
/// [`Claim::Other`], so it can be refused by name instead of being compared against text and
/// quietly failing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    /// The claim was absent.
    Absent,
    /// The claim was text.
    Text(String),
    /// The claim was present but was not text.
    Other(&'static str),
}

impl Claim {
    /// The absent claim.
    pub const ABSENT: Self = Self::Absent;

    /// A claim that was text.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    /// A claim that was present and not text, named by what it was.
    #[must_use]
    pub const fn other(found: &'static str) -> Self {
        Self::Other(found)
    }

    /// The claim's text, when it was text and not empty.
    fn non_empty_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) if !text.is_empty() => Some(text),
            Self::Text(_) | Self::Absent | Self::Other(_) => None,
        }
    }
}

/// The four claims this crate reads, exactly as `actor_of` reads them (`server.py`, lines 213-219).
///
/// The fallback order is the reference's and is kept: the client is `azp`, else `client_id`, else the
/// empty string; the subject is `preferred_username`, else `sub`, else the empty string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimSet {
    /// The authorized party: the client the token was issued to.
    pub azp: Claim,
    /// The client identifier, read when `azp` is absent or empty.
    pub client_id: Claim,
    /// The human's user name, read first for the subject.
    pub preferred_username: Claim,
    /// The subject identifier, read when `preferred_username` is absent or empty.
    pub sub: Claim,
}

impl ClaimSet {
    /// A claim set, from claims a verifier has already read.
    #[must_use]
    pub const fn new(azp: Claim, client_id: Claim, preferred_username: Claim, sub: Claim) -> Self {
        Self {
            azp,
            client_id,
            preferred_username,
            sub,
        }
    }

    /// The claims that describe no identity at all.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            azp: Claim::Absent,
            client_id: Claim::Absent,
            preferred_username: Claim::Absent,
            sub: Claim::Absent,
        }
    }

    /// The actor these claims describe.
    ///
    /// A claim that is present and not text is refused ([`Refusal::ClaimNotText`]) even when the
    /// fallback would not have read it: a verifier that passed on a malformed claim has not
    /// established an identity, and picking around it would be the reference's silent behaviour
    /// (measured: a numeric `azp` becomes the client, `5`).
    pub fn actor(&self) -> Result<Actor, Refusal> {
        for (field, claim) in [
            ("azp", &self.azp),
            ("client_id", &self.client_id),
            ("preferred_username", &self.preferred_username),
            ("sub", &self.sub),
        ] {
            if let Claim::Other(found) = claim {
                return Err(Refusal::ClaimNotText { field, found });
            }
        }
        let client = self
            .azp
            .non_empty_text()
            .or_else(|| self.client_id.non_empty_text())
            .unwrap_or_default();
        let subject = self
            .preferred_username
            .non_empty_text()
            .or_else(|| self.sub.non_empty_text())
            .unwrap_or_default();
        Ok(Actor::new(client, subject))
    }

    /// A claim set from a parsed claims object.
    ///
    /// This reads a data tree, not a token: decoding a token's payload and checking its signature is
    /// the verifier's job ([gotcha 1](crate#gotchas)). A payload that is not an object is refused
    /// ([`Refusal::ClaimsNotObject`]), which is the measured crash in `actor_of` when the payload is
    /// an array or a string.
    pub fn from_value(value: &crate::value::Value) -> Result<Self, Refusal> {
        if !matches!(value, crate::value::Value::Object(_)) {
            return Err(Refusal::ClaimsNotObject {
                found: value.kind(),
            });
        }
        Ok(Self {
            azp: claim_of(value, "azp"),
            client_id: claim_of(value, "client_id"),
            preferred_username: claim_of(value, "preferred_username"),
            sub: claim_of(value, "sub"),
        })
    }

    /// A caller built from these claims, with the verifier's verdict.
    ///
    /// [`Verification::Verified`] is an assertion the caller makes on behalf of its verifier; this
    /// crate cannot check it and does not try. It is a separate type from the claims so the
    /// assertion is a visible line in the caller's code rather than a boolean hidden in a parse.
    pub fn caller(&self, verification: Verification) -> Result<Caller, Refusal> {
        let actor = self.actor()?;
        Ok(match verification {
            Verification::Verified => Caller::Verified(actor),
            Verification::Unverified => Caller::Unverified(actor),
        })
    }
}

/// Whether a verifier checked the claims a caller presents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verification {
    /// The caller's verifier checked the claims.
    Verified,
    /// Nothing verified the claims.
    Unverified,
}

/// A client and the subject it acts for, both already read and already checked to be text.
///
/// The client may be the empty string, which is the reference's unnamed client: it is refused for
/// answering and sending ([`Refusal::ClientUnnamed`]) and may only list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    client: String,
    subject: String,
}

impl Actor {
    /// An actor from claims a verifier has read.
    #[must_use]
    pub fn new(client: impl Into<String>, subject: impl Into<String>) -> Self {
        Self {
            client: client.into(),
            subject: subject.into(),
        }
    }

    /// The client the token was issued to, possibly empty.
    #[must_use]
    pub fn client(&self) -> &str {
        &self.client
    }

    /// The subject the client acts for, possibly empty.
    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }
}

/// Who is calling, and how strongly that identity is established.
///
/// Listing needs no actor at all, so it is a free function over the state
/// ([`listing`](crate::listing())). Answering and sending need a [`Caller::Verified`] whose client the
/// policy names, which is what [`Caller::answerer`] and [`Caller::speaker`] return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// A caller whose claims a verifier checked.
    Verified(Actor),
    /// A caller that presented claims nothing checked.
    Unverified(Actor),
    /// No caller at all.
    Anonymous,
}

impl Caller {
    /// A caller whose verifier checked its claims.
    ///
    /// This is the marker [gotcha 1](crate#gotchas) asks for: the crate has no path from raw claims
    /// to this variant, so naming it is the caller's explicit assertion that a verifier ran. Wire
    /// it at the one line where your verifier returns.
    #[must_use]
    pub const fn verified(actor: Actor) -> Self {
        Self::Verified(actor)
    }

    /// A caller whose claims nothing checked.
    #[must_use]
    pub const fn unverified(actor: Actor) -> Self {
        Self::Unverified(actor)
    }

    /// No caller.
    #[must_use]
    pub const fn anonymous() -> Self {
        Self::Anonymous
    }

    /// The client this caller presents, when it presents one.
    #[must_use]
    pub fn client(&self) -> Option<&str> {
        match self {
            Self::Verified(actor) | Self::Unverified(actor) => Some(actor.client()),
            Self::Anonymous => None,
        }
    }

    /// The actor, if this caller's identity was verified and the policy names its client for
    /// answering.
    ///
    /// The verification gate runs first ([gotcha 1](crate#gotchas)) and the client gate second,
    /// which is the reference's order for the client gate but not its order overall: it has no
    /// verification gate at all.
    pub fn answerer(&self, policy: &Policy) -> Result<Answerer, Refusal> {
        Ok(Answerer {
            actor: self.admit(policy, Rule::Answer)?.clone(),
        })
    }

    /// The actor, if this caller's identity was verified and the policy names its client for
    /// sending.
    pub fn speaker(&self, policy: &Policy) -> Result<Speaker, Refusal> {
        Ok(Speaker {
            actor: self.admit(policy, Rule::Send)?.clone(),
        })
    }

    /// The one gate both acts share.
    fn admit<'a>(&'a self, policy: &Policy, rule: Rule) -> Result<&'a Actor, Refusal> {
        match self {
            Self::Anonymous => Err(Refusal::ActorAnonymous),
            Self::Unverified(actor) => Err(Refusal::ActorUnverified {
                client: actor.client().to_owned(),
            }),
            Self::Verified(actor) => {
                if actor.client().is_empty() {
                    return Err(Refusal::ClientUnnamed);
                }
                if policy.admits(rule, actor.client()) {
                    Ok(actor)
                } else {
                    Err(match rule {
                        Rule::Answer => Refusal::ClientNotAnswerClient {
                            client: actor.client().to_owned(),
                            allowed: policy.allowed_text(rule),
                        },
                        Rule::Send => Refusal::ClientNotSendClient {
                            client: actor.client().to_owned(),
                            allowed: policy.allowed_text(rule),
                        },
                    })
                }
            }
        }
    }
}

/// A verified caller the answer policy admits.
///
/// Only [`Caller::answerer`] builds one, so [`answer`](crate::answer()) cannot be reached by an
/// unverified, anonymous or unlisted client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answerer {
    actor: Actor,
}

impl Answerer {
    /// The client that will be recorded as the answer's author.
    #[must_use]
    pub fn client(&self) -> &str {
        self.actor.client()
    }

    /// The subject that will be recorded beside it.
    #[must_use]
    pub fn subject(&self) -> &str {
        self.actor.subject()
    }
}

/// A verified caller the send policy admits.
///
/// Only [`Caller::speaker`] builds one, so [`send`](crate::send()) cannot be reached by an unverified,
/// anonymous or unlisted client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Speaker {
    actor: Actor,
}

impl Speaker {
    /// The client that will be recorded as the message's author.
    #[must_use]
    pub fn client(&self) -> &str {
        self.actor.client()
    }

    /// The subject it acts for.
    #[must_use]
    pub fn subject(&self) -> &str {
        self.actor.subject()
    }
}

/// One claim from a parsed object: absent, null and text read as themselves; anything else is
/// carried as the shape it was, so the actor refuses it by name.
fn claim_of(value: &crate::value::Value, name: &str) -> Claim {
    match value.get(name) {
        None | Some(crate::value::Value::Null) => Claim::Absent,
        Some(crate::value::Value::Text(text)) => Claim::Text(text.clone()),
        Some(other) => Claim::Other(other.kind()),
    }
}
