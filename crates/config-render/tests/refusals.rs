//! The refusals a proxy render owns: duplicate resources, an unknown middleware, an unknown default
//! certificate, and an output path that leaves its root.
//!
//! Each of these was a silent drop, a `KeyError` or a `SystemExit` in the reference. Here each is a
//! typed error with a code a caller can match on.

mod common;

use config_render::{
    Certificate, Ingress, MiddlewareKind, NamedMiddleware, Profile, ProxyDeployment, ProxyPaths,
    Router, ServiceSpec, TlsSpec, proxy,
};

fn ingress(routers: Vec<Router>, services: Vec<ServiceSpec>) -> Ingress {
    Ingress {
        routers,
        middlewares: Vec::new(),
        services,
        tls: None,
    }
}

fn router(name: &str) -> Router {
    Router {
        name: name.to_owned(),
        rule: "Host(`a.example.test`)".to_owned(),
        entrypoints: vec!["websecure".to_owned()],
        service: "portal".to_owned(),
        middlewares: Vec::new(),
        tls: false,
        priority: None,
    }
}

fn service(name: &str) -> ServiceSpec {
    ServiceSpec {
        name: name.to_owned(),
        servers: vec!["http://192.0.2.3:8000".to_owned()],
        pass_host_header: false,
    }
}

fn render(ingress: Ingress) -> Result<config_render::ProxyRender, config_render::Error> {
    proxy::render(
        &common::proxy_deployment(),
        &common::profile(),
        &common::purpose_with(ingress),
    )
}

#[test]
fn two_routers_with_one_name_are_refused() {
    let refused = render(ingress(
        vec![router("web"), router("web")],
        vec![service("portal")],
    ))
    .expect_err("a duplicate router");
    assert_eq!(refused.code(), "duplicate-resource");
    assert!(refused.to_string().contains("router"));
}

#[test]
fn two_services_with_one_name_are_refused() {
    let refused = render(ingress(
        vec![router("web")],
        vec![service("portal"), service("portal")],
    ))
    .expect_err("a duplicate service");
    assert_eq!(refused.code(), "duplicate-resource");
    assert!(refused.to_string().contains("service"));
}

#[test]
fn two_middlewares_with_one_name_are_refused() {
    let middleware = NamedMiddleware {
        name: "headers".to_owned(),
        kind: MiddlewareKind::Headers(config_render::HeaderRules::default()),
    };
    let mut ingress = ingress(vec![router("web")], vec![service("portal")]);
    ingress.middlewares = vec![middleware.clone(), middleware];
    let refused = render(ingress).expect_err("a duplicate middleware");
    assert_eq!(refused.code(), "duplicate-resource");
}

#[test]
fn an_unknown_middleware_is_refused_rather_than_dropped() {
    let mut ingress = ingress(vec![router("web")], vec![service("portal")]);
    ingress.middlewares = vec![NamedMiddleware {
        name: "compress".to_owned(),
        kind: MiddlewareKind::Other("compress".to_owned()),
    }];
    let refused = render(ingress).expect_err("an unknown middleware");
    assert_eq!(refused.code(), "unsupported-middleware");
    assert!(refused.to_string().contains("compress"));
}

#[test]
fn an_unknown_default_certificate_is_refused() {
    let mut ingress = ingress(vec![router("web")], vec![service("portal")]);
    ingress.tls = Some(TlsSpec {
        certificates: vec![Certificate {
            name: "wildcard".to_owned(),
            cert_file: "/certs/fullchain.pem".to_owned(),
            key_file: "/certs/key.pem".to_owned(),
            stores: Vec::new(),
        }],
        default_certificate: "missing".to_owned(),
        options: None,
    });
    let refused = render(ingress).expect_err("an unknown default certificate");
    assert_eq!(refused.code(), "unknown-default-certificate");
}

#[test]
fn two_certificates_with_one_name_are_refused() {
    let certificate = Certificate {
        name: "wildcard".to_owned(),
        cert_file: "/certs/fullchain.pem".to_owned(),
        key_file: "/certs/key.pem".to_owned(),
        stores: Vec::new(),
    };
    let mut ingress = ingress(vec![router("web")], vec![service("portal")]);
    ingress.tls = Some(TlsSpec {
        certificates: vec![certificate.clone(), certificate],
        default_certificate: "wildcard".to_owned(),
        options: None,
    });
    let refused = render(ingress).expect_err("a duplicate certificate");
    assert_eq!(refused.code(), "duplicate-resource");
}

#[test]
fn an_output_path_that_leaves_its_root_is_refused() {
    for path in [
        "../proxy.yaml",
        "/etc/proxy.yaml",
        "",
        "dynamic//routes.yaml",
        "a/./b",
    ] {
        let deployment = ProxyDeployment {
            static_document: common::static_document(),
            paths: Some(ProxyPaths {
                static_path: Some(path.to_owned()),
                ..ProxyPaths::default()
            }),
        };
        let refused = proxy::render(
            &deployment,
            &common::profile(),
            &common::purpose_with(ingress(vec![router("web")], vec![service("portal")])),
        )
        .expect_err("an unsafe path");
        assert_eq!(refused.code(), "unsafe-path", "{path:?}");
    }
}

#[test]
fn a_static_document_that_is_not_a_mapping_cannot_be_written() {
    let files = [config_render::RenderedFile {
        path: "config/proxy.yaml".to_owned(),
        document: config_render::Value::Seq(vec![config_render::Value::Bool(true)]),
    }];
    let refused = proxy::dump_all(&files).expect_err("a sequence is not a configuration");
    assert_eq!(refused.code(), "json-parse");
}

#[test]
fn a_profile_whose_paths_are_unsafe_is_refused() {
    let mut profile = Profile::default();
    profile.proxy.dynamic_dir = "../outside".to_owned();
    let refused = proxy::render(
        &common::proxy_deployment(),
        &profile,
        &common::purpose_with(ingress(vec![router("web")], vec![service("portal")])),
    )
    .expect_err("an unsafe profile path");
    assert_eq!(refused.code(), "unsafe-path");
}
