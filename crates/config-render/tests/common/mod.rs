//! Neutral fixtures: one installation's records, a deployment for each dialect, and helpers.
//!
//! The names here are documentation names (`example.test`, `192.0.2.0/24`, `198.51.100.0/24`) and
//! the vocabulary is the profile's neutral default, so nothing in a test carries a product or an
//! estate. The shapes are the reference's: six hosts and fifteen aliases for the resolver, two
//! agents and two purposes for the plane, and three ingress blocks for the proxy.

#![allow(dead_code)]

use std::collections::BTreeMap;

use config_render::{
    AccessAction, AccessRule, AgentRecord, Alias, AliasGroup, Certificate, DnsDeployment,
    HeaderRules, HostRecord, IdentityDeployment, Ingress, MiddlewareKind, NamedMiddleware,
    PlaneEntry, Profile, ProxyDeployment, ProxyPaths, Purpose, PurposeRecord, Router, Scope,
    ServerWiring, ServiceSpec, TlsSpec, TransportKey, Value,
};

/// The public key of the first agent, published base64 as `nmoAh9AanhenuLfvmEKNE9Q3UX1KESe5kPupuFcH76I=`.
pub const PUBLIC_ALPHA: &str = "9e6a0087d01a9e17a7b8b7ef98428d13d437517d4a1127b990fba9b85707efa2";
/// The public key of the second agent, published base64 as `MVC0zILnnw/mnCgfVmA/j76WOYvdLmSWHYM/0IUmZBM=`.
pub const PUBLIC_BETA: &str = "3150b4cc82e79f0fe69c281f56603f8fbe96398bdd2e64961d833fd085266413";
/// The base64 form of [`PUBLIC_ALPHA`], as the TXT record carries it.
pub const PUBLIC_ALPHA_B64: &str = "nmoAh9AanhenuLfvmEKNE9Q3UX1KESe5kPupuFcH76I=";
/// The base64 form of [`PUBLIC_BETA`], as the TXT record carries it.
pub const PUBLIC_BETA_B64: &str = "MVC0zILnnw/mnCgfVmA/j76WOYvdLmSWHYM/0IUmZBM=";
/// The community every transport key in the fixtures belongs to.
pub const COMMUNITY: &str = "9f6e2773-73be-4986-bc96-268d9d26057c";
/// The relay every transport key in the fixtures is registered on.
pub const RELAY: &str = "wss://relay.example.test";

/// The profile: the crate's neutral defaults.
#[must_use]
pub fn profile() -> Profile {
    Profile::default()
}

fn scope(publish: bool, ptr: Option<&str>) -> Scope {
    Scope {
        publish,
        ptr: ptr.map(str::to_owned),
    }
}

fn addresses(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(view, address)| ((*view).to_owned(), (*address).to_owned()))
        .collect()
}

/// Six hosts, publishing in one or two views, three of them with a LAN name.
#[must_use]
pub fn hosts() -> Vec<HostRecord> {
    vec![
        HostRecord {
            id: "host:gateway".to_owned(),
            fqdn: "gateway.overlay.example.".to_owned(),
            lan_name: None,
            zone: "overlay.example.".to_owned(),
            addresses: addresses(&[("overlay", "192.0.2.1")]),
            scopes: BTreeMap::from([
                (
                    "overlay".to_owned(),
                    scope(true, Some("gateway.overlay.example.")),
                ),
                ("lan".to_owned(), scope(false, None)),
            ]),
        },
        HostRecord {
            id: "host:edge-proxy".to_owned(),
            fqdn: "edge-proxy.overlay.example.".to_owned(),
            lan_name: None,
            zone: "overlay.example.".to_owned(),
            addresses: addresses(&[("overlay", "192.0.2.1")]),
            scopes: BTreeMap::from([
                ("overlay".to_owned(), scope(true, None)),
                ("lan".to_owned(), scope(false, None)),
            ]),
        },
        HostRecord {
            id: "host:workstation".to_owned(),
            fqdn: "workstation.overlay.example.".to_owned(),
            lan_name: None,
            zone: "overlay.example.".to_owned(),
            addresses: addresses(&[("overlay", "192.0.2.2")]),
            scopes: BTreeMap::from([
                (
                    "overlay".to_owned(),
                    scope(true, Some("workstation.overlay.example.")),
                ),
                ("lan".to_owned(), scope(false, None)),
            ]),
        },
        HostRecord {
            id: "host:laptop".to_owned(),
            fqdn: "laptop.overlay.example.".to_owned(),
            lan_name: Some("laptop.lan.example.".to_owned()),
            zone: "overlay.example.".to_owned(),
            addresses: addresses(&[("overlay", "192.0.2.6"), ("lan", "198.51.100.173")]),
            scopes: BTreeMap::from([
                (
                    "overlay".to_owned(),
                    scope(true, Some("laptop.overlay.example.")),
                ),
                (
                    "lan".to_owned(),
                    scope(true, Some("laptop.overlay.example.")),
                ),
            ]),
        },
        HostRecord {
            id: "host:app-host".to_owned(),
            fqdn: "app-host.overlay.example.".to_owned(),
            lan_name: Some("apphost.lan.example.".to_owned()),
            zone: "overlay.example.".to_owned(),
            addresses: addresses(&[("overlay", "192.0.2.8"), ("lan", "198.51.100.157")]),
            scopes: BTreeMap::from([
                (
                    "overlay".to_owned(),
                    scope(true, Some("app-host.overlay.example.")),
                ),
                (
                    "lan".to_owned(),
                    scope(true, Some("app-host.overlay.example.")),
                ),
            ]),
        },
        HostRecord {
            id: "host:web-host".to_owned(),
            fqdn: "web-host.overlay.example.".to_owned(),
            lan_name: Some("webhost.lan.example.".to_owned()),
            zone: "overlay.example.".to_owned(),
            addresses: addresses(&[("overlay", "192.0.2.3"), ("lan", "198.51.100.212")]),
            scopes: BTreeMap::from([
                (
                    "overlay".to_owned(),
                    scope(true, Some("web-host.overlay.example.")),
                ),
                (
                    "lan".to_owned(),
                    scope(true, Some("web-host.overlay.example.")),
                ),
            ]),
        },
    ]
}

fn alias(name: &str) -> Alias {
    Alias {
        name: name.to_owned(),
        fqdn: false,
        scopes: Vec::new(),
    }
}

/// Fifteen aliases: eight on the web host, seven on the application host, one of them fully
/// qualified and overlay only.
#[must_use]
pub fn aliases() -> Vec<AliasGroup> {
    vec![
        AliasGroup {
            host: "host:app-host".to_owned(),
            aliases: vec![
                alias("code"),
                alias("identity"),
                alias("console"),
                alias("secrets"),
                alias("workflow"),
                alias("docs"),
                Alias {
                    name: "accounts.example.net.".to_owned(),
                    fqdn: true,
                    scopes: vec!["overlay".to_owned()],
                },
            ],
        },
        AliasGroup {
            host: "host:web-host".to_owned(),
            aliases: vec![
                alias("social"),
                alias("forum"),
                alias("mail"),
                alias("proxy"),
                alias("media"),
                alias("queue"),
                alias("guide"),
                alias("habits"),
            ],
        },
    ]
}

/// The resolver deployment: two views, five access-control rules and two forwarders.
#[must_use]
pub fn resolver_deployment() -> DnsDeployment {
    DnsDeployment {
        server: ServerWiring {
            interfaces: vec!["192.0.2.8".to_owned(), "198.51.100.157".to_owned()],
            port: None,
            verbosity: None,
            access_control: vec![
                AccessRule {
                    network: "192.0.2.0/24".to_owned(),
                    action: AccessAction::Allow,
                    view: Some("overlay".to_owned()),
                },
                AccessRule {
                    network: "198.51.100.0/24".to_owned(),
                    action: AccessAction::Allow,
                    view: Some("lan".to_owned()),
                },
                AccessRule {
                    network: "127.0.0.1/32".to_owned(),
                    action: AccessAction::Allow,
                    view: None,
                },
                AccessRule {
                    network: "0.0.0.0/0".to_owned(),
                    action: AccessAction::Refuse,
                    view: None,
                },
                AccessRule {
                    network: "::/0".to_owned(),
                    action: AccessAction::Refuse,
                    view: None,
                },
            ],
        },
        local_zones: vec![
            "overlay.example.".to_owned(),
            "lan.example.".to_owned(),
            "tenant.example.".to_owned(),
        ],
        views: vec!["overlay".to_owned(), "lan".to_owned()],
        default_ttl: None,
        forwarders: vec!["192.0.2.53".to_owned(), "198.51.100.53".to_owned()],
    }
}

/// The identity deployment: one relay, one community, one zone.
#[must_use]
pub fn identity_deployment() -> IdentityDeployment {
    IdentityDeployment {
        relay_url: RELAY.to_owned(),
        community_id: Some(COMMUNITY.to_owned()),
        well_known_url: Some(format!("{RELAY}/.well-known/identity")),
        dns_zone: "example.test.".to_owned(),
        dns_ttl: None,
        service: None,
        identity_suffix: None,
        port: None,
        require_purpose: None,
    }
}

/// One agent on the plane.
#[must_use]
pub fn agent(name: &str, public_key: &str) -> AgentRecord {
    AgentRecord {
        id: format!("agent:{name}"),
        name: name.to_owned(),
        transport_keys: vec![TransportKey {
            transport: "identity".to_owned(),
            relay: RELAY.to_owned(),
            community: Some(COMMUNITY.to_owned()),
            public_key: public_key.to_owned(),
        }],
    }
}

/// One purpose record for an agent, speaking on the plane.
#[must_use]
pub fn purpose(name: &str) -> PurposeRecord {
    PurposeRecord {
        id: format!("purpose:{name}"),
        subject: Some(format!("agent:{name}")),
        purpose: Some(format!("{name} does a thing.")),
        planes: vec![PlaneEntry {
            plane: "identity".to_owned(),
            role: "speaks".to_owned(),
        }],
    }
}

/// Two agents and their purposes.
#[must_use]
pub fn agents_and_purposes() -> (Vec<AgentRecord>, Vec<PurposeRecord>) {
    (
        vec![agent("alpha", PUBLIC_ALPHA), agent("beta", PUBLIC_BETA)],
        vec![purpose("alpha"), purpose("beta")],
    )
}

/// A static document for the proxy, as a caller's parser would hand it over.
#[must_use]
pub fn static_document() -> Value {
    config_render::json::parse(
        r#"{
            "entryPoints": {"websecure": {"address": ":443"}},
            "providers": {"file": {"directory": "/etc/proxy/dynamic", "watch": true}},
            "log": {"level": "INFO"}
        }"#,
    )
    .expect("a static document")
}

/// The platform ingress: five routers, each serving both roots, and LAN backends.
#[must_use]
pub fn platform_ingress() -> Ingress {
    let router = |name: &str, service: &str| Router {
        name: name.to_owned(),
        rule: format!("Host(`{name}.overlay.example`) || Host(`{name}.lan.example`)"),
        entrypoints: vec!["websecure".to_owned()],
        service: service.to_owned(),
        middlewares: Vec::new(),
        tls: true,
        priority: None,
    };
    let service = |name: &str, port: u16| ServiceSpec {
        name: name.to_owned(),
        servers: vec![format!("http://198.51.100.157:{port}")],
        pass_host_header: false,
    };
    let names = ["code", "identity", "console", "workflow", "docs"];
    let ports = [8001_u16, 8002, 8003, 8004, 8005];
    Ingress {
        routers: names.iter().map(|name| router(name, name)).collect(),
        middlewares: Vec::new(),
        services: names
            .iter()
            .zip(ports)
            .map(|(name, port)| service(name, port))
            .collect(),
        tls: None,
    }
}

/// The path ingress: three routers whose host alternation is parenthesised before a path condition.
#[must_use]
pub fn path_ingress() -> Ingress {
    let router = |name: &str, rule: &str, middlewares: Vec<&str>, priority: Option<i64>| Router {
        name: name.to_owned(),
        rule: rule.to_owned(),
        entrypoints: vec!["websecure".to_owned()],
        service: format!("{name}-service"),
        middlewares: middlewares.iter().map(|name| (*name).to_owned()).collect(),
        tls: true,
        priority,
    };
    Ingress {
        routers: vec![
            router(
                "feed-stream",
                "(Host(`feed.overlay.example`) || Host(`feed.lan.example`)) && PathPrefix(`/stream`)",
                vec!["proxy-headers"],
                Some(20),
            ),
            router(
                "feed-activity",
                "(Host(`feed.overlay.example`) || Host(`feed.lan.example`)) && PathPrefix(`/activity`)",
                vec!["proxy-headers", "secure-headers"],
                None,
            ),
            router(
                "feed-api",
                "(Host(`feed.overlay.example`) || Host(`feed.lan.example`)) && PathPrefix(`/api`)",
                vec!["proxy-headers", "secure-headers", "internal-only"],
                Some(10),
            ),
        ],
        middlewares: vec![
            NamedMiddleware {
                name: "proxy-headers".to_owned(),
                kind: MiddlewareKind::Headers(HeaderRules {
                    custom_request_headers: vec![(
                        "X-Forwarded-Proto".to_owned(),
                        "https".to_owned(),
                    )],
                    ..HeaderRules::default()
                }),
            },
            NamedMiddleware {
                name: "secure-headers".to_owned(),
                kind: MiddlewareKind::Headers(HeaderRules {
                    sts_seconds: Some(31_536_000),
                    sts_include_subdomains: Some(true),
                    sts_preload: Some(true),
                    content_type_nosniff: Some(true),
                    referrer_policy: Some("strict-origin-when-cross-origin".to_owned()),
                    custom_frame_options_value: Some("SAMEORIGIN".to_owned()),
                    ..HeaderRules::default()
                }),
            },
            NamedMiddleware {
                name: "internal-only".to_owned(),
                kind: MiddlewareKind::IpAllowList {
                    source_range: vec!["198.51.100.0/24".to_owned(), "192.0.2.0/24".to_owned()],
                },
            },
            NamedMiddleware {
                name: "inbox-rate".to_owned(),
                kind: MiddlewareKind::RateLimit {
                    average: 30,
                    burst: 10,
                    period: Some("1m".to_owned()),
                },
            },
        ],
        services: vec![
            ServiceSpec {
                name: "feed-stream-service".to_owned(),
                servers: vec!["http://192.0.2.3:8010".to_owned()],
                pass_host_header: true,
            },
            ServiceSpec {
                name: "feed-activity-service".to_owned(),
                servers: vec!["http://192.0.2.3:8011".to_owned()],
                pass_host_header: true,
            },
            ServiceSpec {
                name: "feed-api-service".to_owned(),
                servers: vec!["http://192.0.2.3:8012".to_owned()],
                pass_host_header: true,
            },
        ],
        tls: None,
    }
}

/// The edge ingress: TLS merged into the routes document, two certificates, one default.
#[must_use]
pub fn edge_ingress() -> Ingress {
    Ingress {
        routers: vec![
            Router {
                name: "health".to_owned(),
                rule: "Host(`edge.example.net`) && Path(`/health`)".to_owned(),
                entrypoints: vec!["websecure".to_owned()],
                service: "portal".to_owned(),
                middlewares: vec!["proxy-headers".to_owned()],
                tls: true,
                priority: Some(100),
            },
            Router {
                name: "portal".to_owned(),
                rule: "Host(`edge.example.net`) || Host(`www.example.net`)".to_owned(),
                entrypoints: vec!["websecure".to_owned()],
                service: "portal".to_owned(),
                middlewares: vec!["proxy-headers".to_owned(), "internal-only".to_owned()],
                tls: true,
                priority: Some(10),
            },
        ],
        middlewares: vec![
            NamedMiddleware {
                name: "proxy-headers".to_owned(),
                kind: MiddlewareKind::Headers(HeaderRules {
                    custom_request_headers: vec![(
                        "X-Forwarded-Proto".to_owned(),
                        "https".to_owned(),
                    )],
                    ..HeaderRules::default()
                }),
            },
            NamedMiddleware {
                name: "internal-only".to_owned(),
                kind: MiddlewareKind::IpAllowList {
                    source_range: vec!["198.51.100.0/24".to_owned()],
                },
            },
            NamedMiddleware {
                name: "web-to-websecure".to_owned(),
                kind: MiddlewareKind::RedirectScheme {
                    scheme: "https".to_owned(),
                    port: Some(config_render::Port::of(443)),
                    permanent: Some(true),
                },
            },
        ],
        services: vec![ServiceSpec {
            name: "portal".to_owned(),
            servers: vec!["http://192.0.2.3:8010".to_owned()],
            pass_host_header: true,
        }],
        tls: Some(TlsSpec {
            certificates: vec![
                Certificate {
                    name: "example-net-wildcard".to_owned(),
                    cert_file: "/etc/proxy/certs/fullchain.pem".to_owned(),
                    key_file: "/etc/proxy/certs/example.net.key".to_owned(),
                    stores: vec!["default".to_owned()],
                },
                Certificate {
                    name: "other-net-wildcard".to_owned(),
                    cert_file: "/etc/proxy/certs/other.pem".to_owned(),
                    key_file: "/etc/proxy/certs/other.key".to_owned(),
                    stores: vec!["default".to_owned()],
                },
            ],
            default_certificate: "example-net-wildcard".to_owned(),
            options: Some(
                config_render::json::parse(
                    r#"{"modern": {"minVersion": "VersionTLS12", "sniStrict": true}}"#,
                )
                .expect("tls options"),
            ),
        }),
    }
}

/// A proxy deployment with no layout override.
#[must_use]
pub fn proxy_deployment() -> ProxyDeployment {
    ProxyDeployment {
        static_document: static_document(),
        paths: None,
    }
}

/// A proxy deployment that merges TLS into the routes document.
#[must_use]
pub fn merged_deployment() -> ProxyDeployment {
    ProxyDeployment {
        static_document: static_document(),
        paths: Some(ProxyPaths {
            static_path: Some("proxy.yaml".to_owned()),
            merge_tls: true,
            ..ProxyPaths::default()
        }),
    }
}

/// A purpose with one ingress block.
#[must_use]
pub fn purpose_with(ingress: Ingress) -> Purpose {
    Purpose {
        id: "purpose:edge".to_owned(),
        ingress: Some(ingress),
    }
}

/// The fixture render: six hosts, fifteen aliases, two views.
///
/// # Panics
///
/// Panics when the fixture does not render, which is a broken fixture rather than a broken test.
#[must_use]
pub fn resolver_render() -> config_render::DnsRender {
    config_render::dns::render(&resolver_deployment(), &profile(), &hosts(), &aliases())
        .expect("the fixture renders")
}

/// The fixture identity render: two agents and their purposes.
///
/// # Panics
///
/// Panics when the fixture does not render.
#[must_use]
pub fn identity_render() -> config_render::IdentityRender {
    let (agents, purposes) = agents_and_purposes();
    config_render::identity::render(&identity_deployment(), &profile(), &agents, &purposes)
        .expect("the fixture renders")
}

/// The pinned document vectors for one proxy fixture, as (path, canonical JSON).
///
/// Read at compile time, so a vector that moves or disappears is a build failure rather than a test
/// that quietly stops checking anything.
#[must_use]
pub fn pinned_proxy_documents(case: &str) -> Vec<(String, String)> {
    match case {
        "platform" => vec![
            (
                "config/proxy.yaml".to_owned(),
                include_str!("../vectors/proxy-platform-config_proxy.yaml.json").to_owned(),
            ),
            (
                "dynamic/routes.yaml".to_owned(),
                include_str!("../vectors/proxy-platform-dynamic_routes.yaml.json").to_owned(),
            ),
        ],
        "paths" => vec![
            (
                "config/proxy.yaml".to_owned(),
                include_str!("../vectors/proxy-paths-config_proxy.yaml.json").to_owned(),
            ),
            (
                "dynamic/routes.yaml".to_owned(),
                include_str!("../vectors/proxy-paths-dynamic_routes.yaml.json").to_owned(),
            ),
        ],
        "edge" => vec![
            (
                "proxy.yaml".to_owned(),
                include_str!("../vectors/proxy-edge-proxy.yaml.json").to_owned(),
            ),
            (
                "dynamic/routes.yaml".to_owned(),
                include_str!("../vectors/proxy-edge-dynamic_routes.yaml.json").to_owned(),
            ),
        ],
        _ => Vec::new(),
    }
}

/// The record text of every `local-data:` line in a rendered configuration.
#[must_use]
pub fn local_data(text: &str) -> Vec<String> {
    quoted_after(text, "local-data:")
}

/// The record text of every `local-data-ptr:` line in a rendered configuration.
#[must_use]
pub fn local_ptr(text: &str) -> Vec<String> {
    quoted_after(text, "local-data-ptr:")
}

fn quoted_after(text: &str, prefix: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            let rest = trimmed.strip_prefix(prefix)?.trim();
            let inner = rest.strip_prefix('"')?.strip_suffix('"')?;
            Some(inner.to_owned())
        })
        .collect()
}

/// The text of one view block, from `view:` up to the next `view:` or the forward zone.
#[must_use]
pub fn view_block<'a>(text: &'a str, name: &str) -> &'a str {
    let marker = format!("  name: \"{name}\"");
    for block in text.split("view:").skip(1) {
        let head = block.split("forward-zone:").next().unwrap_or(block);
        if head.contains(&marker) {
            return head;
        }
    }
    ""
}
