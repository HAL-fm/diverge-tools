//! The broker gate: membership, tool permission, and what is explicitly not decided.

mod support;

use delegated_commission::{
    Admission, BrokerConfig, BrokerGate, BrokerRefusal, GroupSubscriptions, Method, Subscription,
    Unavailable,
};

struct Subs {
    rows: Vec<Subscription>,
    unavailable: bool,
}

impl Subs {
    fn new(rows: Vec<Subscription>) -> Self {
        Self {
            rows,
            unavailable: false,
        }
    }
}

impl GroupSubscriptions for Subs {
    fn subscriptions(&self, _agent: &str) -> Result<Vec<Subscription>, Unavailable> {
        if self.unavailable {
            return Err(Unavailable::new("the group service is down"));
        }
        Ok(self.rows.clone())
    }
}

fn subscription(id: u64, group: &str, actor: &str, live: bool) -> Subscription {
    Subscription {
        id,
        group: group.to_owned(),
        actor: actor.to_owned(),
        live,
    }
}

fn gate() -> BrokerGate {
    BrokerGate::new(BrokerConfig::new("red", ["publish_card", "write_review"]))
}

#[test]
fn an_unconfigured_broker_refuses_before_anything_matches() {
    // gotcha 10, deviation: the reference's empty group constant matched subscriptions whose group
    // was empty. An unconfigured broker decides nothing.
    let unconfigured = BrokerGate::new(BrokerConfig::new("", ["publish_card"]));
    let source = Subs::new(vec![
        subscription(1, "", "agent-a", true),
        subscription(2, "red", "agent-a", true),
    ]);
    assert_eq!(
        unconfigured.admit("agent-a", &Method::ListTools, &source),
        Err(BrokerRefusal::NotConfigured)
    );
    // The same request against a configured broker is admitted by the subscription for its group.
    assert!(gate().admit("agent-a", &Method::ListTools, &source).is_ok());
}

#[test]
fn an_unidentified_agent_refuses() {
    // gotcha 10, deviation: an empty agent matched a subscription whose actor was empty.
    let source = Subs::new(vec![subscription(1, "red", "", true)]);
    assert_eq!(
        gate().admit("", &Method::ListTools, &source),
        Err(BrokerRefusal::UnidentifiedAgent)
    );
}

#[test]
fn a_membership_is_live_and_for_this_group_and_this_agent() {
    let not_live = Subs::new(vec![subscription(1, "red", "agent-a", false)]);
    assert_eq!(
        gate().admit("agent-a", &Method::ListTools, &not_live),
        Err(BrokerRefusal::NoLiveSubscription)
    );
    let other_group = Subs::new(vec![subscription(1, "blue", "agent-a", true)]);
    assert_eq!(
        gate().admit("agent-a", &Method::ListTools, &other_group),
        Err(BrokerRefusal::NoLiveSubscription)
    );
    let other_agent = Subs::new(vec![subscription(1, "red", "agent-b", true)]);
    assert_eq!(
        gate().admit("agent-a", &Method::ListTools, &other_agent),
        Err(BrokerRefusal::NoLiveSubscription)
    );
}

#[test]
fn the_lowest_live_subscription_identifier_is_held() {
    let source = Subs::new(vec![
        subscription(9, "red", "agent-a", true),
        subscription(3, "red", "agent-a", true),
        subscription(7, "red", "agent-a", true),
    ]);
    let admission = gate()
        .admit("agent-a", &Method::ListTools, &source)
        .expect("a live subscription");
    assert_eq!(
        admission,
        Admission::ListTools {
            subscription: delegated_commission::Held {
                id: 3,
                group: "red".to_owned(),
                actor: "agent-a".to_owned(),
            },
        }
    );
}

#[test]
fn a_tool_call_is_admitted_only_for_an_offered_tool() {
    let source = Subs::new(vec![subscription(1, "red", "agent-a", true)]);
    let admitted = gate()
        .admit(
            "agent-a",
            &Method::CallTool {
                name: "publish_card",
            },
            &source,
        )
        .expect("an offered tool");
    assert!(matches!(
        admitted,
        Admission::CallTool { tool, .. } if tool == "publish_card"
    ));
    assert_eq!(
        gate().admit(
            "agent-a",
            &Method::CallTool {
                name: "delete_card"
            },
            &source
        ),
        Err(BrokerRefusal::ToolNotOffered {
            tool: "delete_card".to_owned()
        })
    );
}

#[test]
fn a_method_that_is_not_a_tool_is_forwarded_without_the_allowlist() {
    // The gate decides membership and tool permission only. A method that is not a tool call is
    // forwarded after the membership check, and the tool list is not consulted.
    let source = Subs::new(vec![subscription(1, "red", "agent-a", true)]);
    let admission = gate()
        .admit(
            "agent-a",
            &Method::Other {
                name: "resources/list",
            },
            &source,
        )
        .expect("a member");
    assert!(matches!(
        admission,
        Admission::Forwarded { method, .. } if method == "resources/list"
    ));
}

#[test]
fn the_tool_listing_is_filtered_and_sorted() {
    let gate = gate();
    assert_eq!(
        gate.offered([
            "write_review",
            "delete_card",
            "publish_card",
            "write_review"
        ]),
        vec!["publish_card".to_owned(), "write_review".to_owned()]
    );
    assert!(gate.offered(Vec::<&str>::new()).is_empty());
    // A broker with no tools offers none, and is still configured.
    let empty = BrokerGate::new(BrokerConfig::new("red", Vec::<String>::new()));
    assert!(empty.config().is_configured());
    assert_eq!(
        empty.admit(
            "agent-a",
            &Method::CallTool {
                name: "publish_card"
            },
            &Subs::new(vec![subscription(1, "red", "agent-a", true)])
        ),
        Err(BrokerRefusal::ToolNotOffered {
            tool: "publish_card".to_owned()
        })
    );
}

#[test]
fn an_unavailable_subscription_source_refuses() {
    let source = Subs {
        rows: Vec::new(),
        unavailable: true,
    };
    assert_eq!(
        gate().admit("agent-a", &Method::ListTools, &source),
        Err(BrokerRefusal::SubscriptionsUnavailable)
    );
}
