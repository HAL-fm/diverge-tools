//! The boundaries: identifiers, endpoints, and the stable codes a caller routes on.
//!
//! Both a declaration and a measurement are keyed by a [`BridgeId`], and a declaration carries an
//! [`Endpoint`]. Refusing them at construction means a table can only hold things that can be judged,
//! and means the report never has to explain what it did with a bridge called `""`.

use bridge_health::{
    BridgeId, Declaration, Endpoint, Latency, MAX_BRIDGE_LEN, MAX_ENDPOINT_LEN, ProbeTable,
    Refusal, Status, Thresholds, Window,
};

fn threshold_pair() -> Thresholds {
    Thresholds::new(Latency::from_millis(20), Latency::from_millis(200))
        .expect("ordered thresholds")
}

fn bridge(text: &str) -> &'static str {
    let refusal = BridgeId::parse(text).expect_err("not a bridge identifier");
    refusal.code()
}

fn endpoint(text: &str) -> &'static str {
    let refusal = Endpoint::parse(text).expect_err("not an endpoint");
    refusal.code()
}

fn endpoint_problem(text: &str) -> &'static str {
    match Endpoint::parse(text) {
        Ok(endpoint) => panic!("expected a refusal, got the endpoint {endpoint}"),
        Err(Refusal::MalformedEndpoint { problem, .. }) => problem,
        Err(other) => panic!("expected a malformed endpoint, got {other}"),
    }
}

#[test]
fn a_bridge_identifier_is_kept_exactly_as_it_was_given() {
    for text in [
        "payments-a",
        "Payments-A",
        "payments:a",
        "diverge:bridge:payments-a",
    ] {
        assert_eq!(
            BridgeId::parse(text).expect("a bridge identifier").as_str(),
            text
        );
    }
    assert_ne!(
        BridgeId::parse("Payments-A").expect("a bridge identifier"),
        BridgeId::parse("payments-a").expect("a bridge identifier"),
        "two spellings are two bridges, never one"
    );
}

#[test]
fn a_bridge_identifier_that_is_not_one_is_refused() {
    assert_eq!(bridge(""), "malformed_bridge");
    assert_eq!(bridge("   "), "malformed_bridge");
    assert_eq!(bridge("payments a"), "malformed_bridge");
    assert_eq!(bridge("payments\ta"), "malformed_bridge");
    assert_eq!(bridge("payments\u{7f}a"), "malformed_bridge");
    assert_eq!(bridge("plat\u{10d}a"), "malformed_bridge");
    assert_eq!(bridge("/payments-a"), "malformed_bridge");
    assert_eq!(bridge("payments-a/"), "malformed_bridge");
    let long = "b".repeat(MAX_BRIDGE_LEN + 1);
    assert_eq!(bridge(&long), "malformed_bridge");
    assert_eq!(MAX_BRIDGE_LEN, 128);
    // One byte under the bound is an identifier.
    let at_bound = "b".repeat(MAX_BRIDGE_LEN);
    assert_eq!(
        BridgeId::parse(&at_bound)
            .expect("an identifier at the bound")
            .as_str()
            .len(),
        MAX_BRIDGE_LEN
    );
}

#[test]
fn a_bridge_refusal_carries_what_arrived_and_what_was_wrong() {
    let refusal = BridgeId::parse("payments a").expect_err("it is refused");
    match &refusal {
        Refusal::MalformedBridge { found, problem } => {
            assert_eq!(found, "payments a");
            assert_eq!(
                *problem,
                "the bridge identifier holds whitespace, a control character or a non-ASCII byte"
            );
        }
        other => panic!("expected a malformed bridge, got {other}"),
    }
    let text = refusal.to_string();
    assert!(text.contains("payments a"), "it names what arrived: {text}");
    assert!(text.contains("whitespace"), "it names the problem: {text}");
}

#[test]
fn an_endpoint_is_a_scheme_and_a_host() {
    for text in [
        "tcp://bridge.internal:7001",
        "https://bridge.internal/health",
        "tcp+h2://[::1]:7001",
        "x://y",
    ] {
        assert_eq!(
            Endpoint::parse(text).expect("an endpoint").as_str(),
            text,
            "{text} should be an endpoint"
        );
    }
}

#[test]
fn an_endpoint_that_is_not_one_is_refused() {
    assert_eq!(endpoint(""), "malformed_endpoint");
    assert_eq!(
        endpoint_problem(""),
        "the endpoint is empty",
        "an absent endpoint is not a default endpoint"
    );
    assert_eq!(endpoint("payments-a"), "malformed_endpoint");
    assert_eq!(
        endpoint_problem("bridge.internal:7001"),
        "the endpoint has no scheme, so it does not say how to reach the bridge"
    );
    assert_eq!(endpoint("://bridge.internal"), "malformed_endpoint");
    assert_eq!(
        endpoint_problem("://bridge.internal"),
        "the endpoint's scheme is not a scheme"
    );
    assert_eq!(endpoint("tcp//bridge.internal"), "malformed_endpoint");
    assert_eq!(endpoint("tcp://"), "malformed_endpoint");
    assert_eq!(
        endpoint_problem("tcp://"),
        "the endpoint names no host after its scheme"
    );
    assert_eq!(endpoint("tcp:///path"), "malformed_endpoint");
    assert_eq!(endpoint("Tcp://bridge.internal"), "malformed_endpoint");
    assert_eq!(endpoint("tcp://bridge internal"), "malformed_endpoint");
    assert_eq!(endpoint("tcp://bridge\ninternal"), "malformed_endpoint");
    let long = format!("tcp://{}", "h".repeat(MAX_ENDPOINT_LEN));
    assert_eq!(endpoint(&long), "malformed_endpoint");
    assert_eq!(MAX_ENDPOINT_LEN, 512);
}

#[test]
fn every_refusal_has_a_stable_code() {
    assert_eq!(
        BridgeId::parse("").expect_err("refused").code(),
        "malformed_bridge"
    );
    assert_eq!(
        Endpoint::parse("").expect_err("refused").code(),
        "malformed_endpoint"
    );
    assert_eq!(
        Status::new(0).expect_err("refused").code(),
        "malformed_status"
    );
    assert_eq!(
        Thresholds::new(Latency::from_micros(0), Latency::from_micros(1))
            .expect_err("refused")
            .code(),
        "malformed_thresholds"
    );
    let declaration = Declaration::new(
        BridgeId::parse("payments-a").expect("a bridge identifier"),
        Endpoint::parse("tcp://bridge.internal:7001").expect("an endpoint"),
        threshold_pair(),
        Window::from_secs(30),
    );
    let mut table = ProbeTable::new(vec![declaration.clone()]).expect("one declaration");
    assert_eq!(
        table.declare(declaration).expect_err("refused").code(),
        "duplicate_declaration"
    );
}

#[test]
fn a_refusal_is_an_error_and_says_something_useful() {
    fn boxed(refusal: Refusal) -> Box<dyn std::error::Error> {
        Box::new(refusal)
    }
    let text = boxed(Refusal::MalformedStatus { found: 600 }).to_string();
    assert!(text.contains("600"), "it names the code: {text}");
    assert!(text.contains("100..=599"), "it names the range: {text}");

    let text = boxed(Refusal::MalformedThresholds {
        problem: "the degrade threshold is zero, so no measurement could ever be healthy",
    })
    .to_string();
    assert!(text.contains("zero"));

    let text = boxed(Refusal::DuplicateDeclaration {
        bridge: BridgeId::parse("payments-a").expect("a bridge identifier"),
    })
    .to_string();
    assert!(text.contains("payments-a"));
    assert!(text.contains("ambiguous"));
}

#[test]
fn a_table_is_built_from_declarations_and_refuses_a_repeat_while_being_built() {
    let first = Declaration::new(
        BridgeId::parse("payments-a").expect("a bridge identifier"),
        Endpoint::parse("tcp://bridge.internal:7001").expect("an endpoint"),
        threshold_pair(),
        Window::from_secs(30),
    );
    let second = Declaration::new(
        BridgeId::parse("payments-a").expect("a bridge identifier"),
        Endpoint::parse("tcp://bridge.internal:7002").expect("an endpoint"),
        Thresholds::new(Latency::from_millis(50), Latency::from_millis(500))
            .expect("ordered thresholds"),
        Window::from_secs(5),
    );
    let refusal = ProbeTable::new(vec![first, second]).expect_err("the same bridge twice");
    assert_eq!(refusal.code(), "duplicate_declaration");
}
