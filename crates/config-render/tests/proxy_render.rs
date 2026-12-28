//! The proxy configuration renderer, ported from the reference's renderer tests.
//!
//! The reference's file is `render_proxy.py` here: its own name carried a product name. The tests are
//! the same shape, over documents compared as values.

mod common;

use config_render::{
    Certificate, Ingress, MiddlewareKind, NamedMiddleware, Profile, ProxyDeployment, ProxyPaths,
    Purpose, Router, ServiceSpec, TlsSpec, Value, proxy,
};

fn render(ingress: Ingress) -> config_render::ProxyRender {
    proxy::render(
        &common::proxy_deployment(),
        &common::profile(),
        &common::purpose_with(ingress),
    )
    .expect("a render")
}

fn render_with(deployment: ProxyDeployment, ingress: Ingress) -> config_render::ProxyRender {
    proxy::render(
        &deployment,
        &common::profile(),
        &common::purpose_with(ingress),
    )
    .expect("a render")
}

/// Every rendered file as one YAML text.
fn yaml_text(render: &config_render::ProxyRender) -> String {
    proxy::dump_all(&render.files)
        .expect("yaml")
        .into_iter()
        .map(|(_, text)| text)
        .collect()
}

fn document<'a>(render: &'a config_render::ProxyRender, path: &str) -> &'a Value {
    render
        .files
        .iter()
        .find(|file| file.path == path)
        .map(|file| &file.document)
        .expect("the file")
}

fn at<'a>(value: &'a Value, path: &[&str]) -> &'a Value {
    let mut current = value;
    for key in path {
        current = current
            .as_map()
            .and_then(|map| map.get(key))
            .expect("the key");
    }
    current
}

// ported: render_proxy.py tests/test_proxy.py::test_same_inputs_same_bytes
#[test]
fn same_inputs_same_bytes() {
    let first = render(common::platform_ingress());
    let second = render(common::platform_ingress());
    let first_text = proxy::dump_all(&first.files).expect("yaml");
    let second_text = proxy::dump_all(&second.files).expect("yaml");
    assert_eq!(first_text, second_text);
}

// ported: render_proxy.py tests/test_proxy.py::test_platform_routes_serve_both_roots
#[test]
fn platform_routes_serve_both_roots() {
    let render = render(common::platform_ingress());
    let routes = document(&render, "dynamic/routes.yaml");
    for name in ["code", "identity", "console", "workflow", "docs"] {
        let rule = at(routes, &["http", "routers", name, "rule"])
            .as_str()
            .unwrap_or_default()
            .to_owned();
        assert!(rule.contains(&format!("{name}.overlay.example")), "{rule}");
        assert!(rule.contains(&format!("{name}.lan.example")), "{rule}");
    }
}

// ported: render_proxy.py tests/test_proxy.py::test_platform_backends_use_the_lan_address
#[test]
fn platform_backends_use_the_lan_address() {
    let render = render(common::platform_ingress());
    let routes = document(&render, "dynamic/routes.yaml");
    for name in ["code", "identity", "console", "workflow", "docs"] {
        let url = at(
            routes,
            &["http", "services", name, "loadBalancer", "servers"],
        )
        .as_seq()
        .and_then(|servers| servers.first())
        .and_then(|server| server.as_map())
        .and_then(|server| server.get("url"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
        assert!(url.starts_with("http://198.51.100.157:"), "{url}");
    }
}

// ported: render_proxy.py tests/test_proxy.py::test_key_is_referenced_not_stored
#[test]
fn key_is_referenced_not_stored() {
    let render = render(common::edge_ingress());
    let tls = document(&render, "dynamic/tls.yaml");
    let certificates = at(tls, &["tls", "certificates"])
        .as_seq()
        .expect("certificates");
    let first = certificates
        .first()
        .and_then(Value::as_map)
        .expect("a certificate");
    assert_eq!(
        first.get("certFile").and_then(Value::as_str),
        Some("/etc/proxy/certs/fullchain.pem")
    );
    assert_eq!(
        first.get("keyFile").and_then(Value::as_str),
        Some("/etc/proxy/certs/example.net.key")
    );
    // Nothing that looks like key material reaches the document.
    let text = yaml_text(&render);
    assert!(!text.contains("PRIVATE KEY"));
}

// ported: render_proxy.py tests/test_proxy.py::test_every_router_serves_both_roots
#[test]
fn every_router_serves_both_roots() {
    let render = render(common::path_ingress());
    let routes = document(&render, "dynamic/routes.yaml");
    let routers = at(routes, &["http", "routers"]).as_map().expect("routers");
    for (name, router) in routers.iter() {
        let rule = router
            .as_map()
            .and_then(|router| router.get("rule"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        assert!(rule.contains(".overlay.example"), "{name}: {rule}");
        assert!(rule.contains(".lan.example"), "{name}: {rule}");
    }
}

// ported: render_proxy.py tests/test_proxy.py::test_path_and_header_conditions_stay_grouped
#[test]
fn path_and_header_conditions_stay_grouped() {
    // Host(a) || Host(b) && PathPrefix binds wrongly; the Host alternation must be parenthesised.
    let render = render(common::path_ingress());
    let routes = document(&render, "dynamic/routes.yaml");
    for name in ["feed-stream", "feed-activity", "feed-api"] {
        let rule = at(routes, &["http", "routers", name, "rule"])
            .as_str()
            .unwrap_or_default()
            .to_owned();
        assert!(rule.starts_with("(Host("), "{name}: {rule}");
    }
}

// ported: render_proxy.py tests/test_proxy.py::test_key_is_referenced_not_stored (second record)
//
// The reference asserted a certificate record carries a key *reference*; here the certificate type has
// no field for key material at all, which is the stronger form of the same rule: a path is all the
// renderer can see.
#[test]
fn a_certificate_carries_paths_only() {
    let certificate = Certificate {
        name: "wildcard".to_owned(),
        cert_file: "/etc/proxy/certs/fullchain.pem".to_owned(),
        key_file: "/etc/proxy/certs/private.key".to_owned(),
        stores: vec!["default".to_owned()],
    };
    let ingress = Ingress {
        routers: vec![Router {
            name: "r".to_owned(),
            rule: "Host(`a.example.test`)".to_owned(),
            entrypoints: vec!["websecure".to_owned()],
            service: "s".to_owned(),
            middlewares: Vec::new(),
            tls: true,
            priority: None,
        }],
        middlewares: Vec::new(),
        services: vec![ServiceSpec {
            name: "s".to_owned(),
            servers: vec!["http://192.0.2.3:8000".to_owned()],
            pass_host_header: false,
        }],
        tls: Some(TlsSpec {
            certificates: vec![certificate],
            default_certificate: "wildcard".to_owned(),
            options: None,
        }),
    };
    let render = render(ingress);
    let text = yaml_text(&render);
    assert!(text.contains("/etc/proxy/certs/private.key"));
    assert!(!text.contains("BEGIN "));
}

// ported: render_proxy.py tests/test_proxy.py::test_render_reproduces_the_live_files
#[test]
fn render_reproduces_the_live_files() {
    // The reference compared its render with a capture of the live proxy, parsed per file. The same
    // idea: the pinned vector is the live document, and the render must equal it as a value.
    let render = render_with(common::merged_deployment(), common::edge_ingress());
    for (path, expected) in common::pinned_proxy_documents("edge") {
        let live = config_render::json::parse(&expected).expect("a pinned document");
        assert_eq!(document(&render, &path), &live, "{path}");
    }
}

// ported: render_proxy.py tests/test_proxy.py::test_tls_is_merged_into_routes_not_a_second_file
#[test]
fn tls_is_merged_into_routes_not_a_second_file() {
    let render = render_with(common::merged_deployment(), common::edge_ingress());
    let routes = document(&render, "dynamic/routes.yaml");
    assert!(routes.as_map().and_then(|map| map.get("tls")).is_some());
    assert!(
        render
            .files
            .iter()
            .all(|file| file.path != "dynamic/tls.yaml")
    );
    assert_eq!(
        at(routes, &["tls", "options", "modern", "minVersion"]).as_str(),
        Some("VersionTLS12")
    );
    assert_eq!(
        at(routes, &["tls", "certificates"])
            .as_seq()
            .map(<[Value]>::len),
        Some(2)
    );
}

// ported: render_proxy.py tests/test_proxy.py::test_health_is_public_and_everything_else_is_internal
#[test]
fn health_is_public_and_everything_else_is_internal() {
    let render = render_with(common::merged_deployment(), common::edge_ingress());
    let routes = document(&render, "dynamic/routes.yaml");
    assert_eq!(
        at(routes, &["http", "routers", "health", "middlewares"])
            .as_seq()
            .map(<[Value]>::len),
        Some(1)
    );
    let health_priority = at(routes, &["http", "routers", "health", "priority"]).as_i64();
    let portal_priority = at(routes, &["http", "routers", "portal", "priority"]).as_i64();
    assert!(health_priority > portal_priority);
    let middlewares = at(routes, &["http", "routers", "portal", "middlewares"])
        .as_seq()
        .expect("middlewares");
    assert!(
        middlewares
            .iter()
            .any(|name| name.as_str() == Some("internal-only"))
    );
}

// ported: render_proxy.py tests/test_proxy.py::test_middleware_types_are_typed_not_free_form
#[test]
fn middleware_types_are_typed_not_free_form() {
    let render = render(common::path_ingress());
    let routes = document(&render, "dynamic/routes.yaml");
    assert_eq!(
        at(
            routes,
            &[
                "http",
                "middlewares",
                "proxy-headers",
                "headers",
                "customRequestHeaders",
                "X-Forwarded-Proto"
            ]
        )
        .as_str(),
        Some("https")
    );
    assert_eq!(
        at(
            routes,
            &[
                "http",
                "middlewares",
                "secure-headers",
                "headers",
                "stsSeconds"
            ]
        )
        .as_i64(),
        Some(31_536_000)
    );
    assert_eq!(
        at(
            routes,
            &[
                "http",
                "middlewares",
                "internal-only",
                "ipAllowList",
                "sourceRange"
            ]
        )
        .as_seq()
        .map(<[Value]>::len),
        Some(2)
    );
}

// ported: render_proxy.py tests/test_proxy.py::test_service_passes_host_header
#[test]
fn service_passes_host_header() {
    let render = render(common::path_ingress());
    let routes = document(&render, "dynamic/routes.yaml");
    assert_eq!(
        at(
            routes,
            &[
                "http",
                "services",
                "feed-stream-service",
                "loadBalancer",
                "passHostHeader"
            ]
        ),
        &Value::Bool(true)
    );
    assert_eq!(
        at(
            routes,
            &[
                "http",
                "services",
                "feed-stream-service",
                "loadBalancer",
                "servers"
            ]
        )
        .as_seq()
        .and_then(|servers| servers.first())
        .and_then(|server| server.as_map())
        .and_then(|server| server.get("url"))
        .and_then(Value::as_str),
        Some("http://192.0.2.3:8010")
    );
}

// ported: render_proxy.py tests/test_proxy.py::test_rendered_tree_is_in_sync_with_itself
#[test]
fn rendered_tree_is_in_sync_with_itself() {
    for (deployment, ingress) in [
        (common::proxy_deployment(), common::platform_ingress()),
        (common::proxy_deployment(), common::path_ingress()),
        (common::merged_deployment(), common::edge_ingress()),
    ] {
        let render = render_with(deployment, ingress);
        let live = render
            .files
            .iter()
            .map(|file| (file.path.clone(), file.document.clone()))
            .collect();
        assert!(!config_render::proxy_drift(&render, &live).is_drift());
    }
}

// ported: render_proxy.py tests/test_proxy.py::test_one_changed_route_is_drift
#[test]
fn one_changed_route_is_drift() {
    let render = render(common::platform_ingress());
    let mut live: std::collections::BTreeMap<String, Value> = render
        .files
        .iter()
        .map(|file| (file.path.clone(), file.document.clone()))
        .collect();
    let routes = render
        .files
        .iter()
        .find(|file| file.path == "dynamic/routes.yaml")
        .expect("routes");
    live.insert(
        "dynamic/routes.yaml".to_owned(),
        with_priority(&routes.document, "code", 7),
    );
    let report = config_render::proxy_drift(&render, &live);
    assert!(report.is_drift());
    assert!(report.text().contains("priority"));
}

/// Give one router a priority, wherever in the document it sits.
fn with_priority(value: &Value, router: &str, priority: i64) -> Value {
    match value {
        Value::Map(map) => {
            let mut out = config_render::Map::new();
            for (key, inner) in map.iter() {
                if key == router
                    && let Some(router) = inner.as_map()
                {
                    let mut changed = router.clone();
                    changed.set("priority", priority);
                    out.set(key, Value::Map(changed));
                    continue;
                }
                out.set(key, with_priority(inner, router, priority));
            }
            Value::Map(out)
        }
        Value::Seq(items) => Value::Seq(
            items
                .iter()
                .map(|item| with_priority(item, router, priority))
                .collect(),
        ),
        other => other.clone(),
    }
}

// ported: render_proxy.py tests/test_proxy.py::test_no_private_key_material_is_committed
#[test]
fn no_private_key_material_is_committed() {
    let markers = [
        "BEGIN ".to_owned() + "PRIVATE KEY",
        "BEGIN X25519 ".to_owned() + "PRIVATE KEY",
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for entry in walk(root) {
        let Ok(text) = std::fs::read_to_string(&entry) else {
            continue;
        };
        for marker in &markers {
            assert!(
                !text.contains(marker.as_str()),
                "key material in {}",
                entry.display()
            );
        }
    }
}

fn walk(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else if path.is_file() {
            out.push(path);
        }
    }
    out
}

// ported: render_proxy.py tests/test_proxy.py::test_rate_limit_is_a_typed_middleware
#[test]
fn rate_limit_is_a_typed_middleware() {
    let ingress = Ingress {
        routers: vec![Router {
            name: "r".to_owned(),
            rule: "PathPrefix(`/`)".to_owned(),
            entrypoints: vec!["websecure".to_owned()],
            service: "s".to_owned(),
            middlewares: vec!["inbox-rate".to_owned()],
            tls: false,
            priority: None,
        }],
        middlewares: vec![NamedMiddleware {
            name: "inbox-rate".to_owned(),
            kind: MiddlewareKind::RateLimit {
                average: 30,
                burst: 10,
                period: Some("1m".to_owned()),
            },
        }],
        services: vec![ServiceSpec {
            name: "s".to_owned(),
            servers: vec!["http://192.0.2.4:8008".to_owned()],
            pass_host_header: false,
        }],
        tls: None,
    };
    let render = render(ingress);
    let routes = document(&render, "dynamic/routes.yaml");
    let body = at(routes, &["http", "middlewares", "inbox-rate", "rateLimit"]);
    assert_eq!(at(body, &["average"]).as_i64(), Some(30));
    assert_eq!(at(body, &["burst"]).as_i64(), Some(10));
    assert_eq!(at(body, &["period"]).as_str(), Some("1m"));
}

#[test]
fn the_profile_supplies_the_output_paths() {
    let render = render(common::platform_ingress());
    let paths: Vec<&str> = render.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["config/proxy.yaml", "dynamic/routes.yaml"]);

    let mut profile = Profile::default();
    profile.proxy.static_path = "static.yaml".to_owned();
    profile.proxy.dynamic_dir = "routes".to_owned();
    let render = proxy::render(
        &common::proxy_deployment(),
        &profile,
        &common::purpose_with(common::platform_ingress()),
    )
    .expect("a render");
    assert_eq!(
        render
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        ["static.yaml", "routes/routes.yaml"]
    );
}

#[test]
fn a_tls_document_that_is_not_merged_is_a_second_file() {
    let deployment = ProxyDeployment {
        static_document: common::static_document(),
        paths: Some(ProxyPaths {
            merge_tls: false,
            ..ProxyPaths::default()
        }),
    };
    let render = render_with(deployment, common::edge_ingress());
    assert_eq!(render.files.len(), 3);
    assert_eq!(
        render.files.get(2).map(|file| file.path.as_str()),
        Some("dynamic/tls.yaml")
    );
}

#[test]
fn a_purpose_without_an_ingress_block_is_refused() {
    let refused = proxy::render(
        &common::proxy_deployment(),
        &common::profile(),
        &Purpose {
            id: "purpose:none".to_owned(),
            ingress: None,
        },
    )
    .expect_err("no ingress");
    assert_eq!(refused.code(), "no-ingress");
}
