//! Proxy configuration rendering: a purpose record's ingress block and a deployment, nothing else.
//!
//! A purpose record owns the route table, because a route answers "which application does this name
//! reach". The deployment owns everything else: the static wiring (entrypoints, provider, logging)
//! and where the files are written. The renderer joins them into three documents - static, routes
//! and TLS - and refuses a record it cannot turn into a configuration rather than dropping part of
//! it.
//!
//! Middlewares are typed, not free-form: each kind has its own fields, and a type the crate does not
//! know is refused ([`MiddlewareKind::Other`] exists only so the refusal happens here rather than in
//! the caller's parser). A header middleware takes an allow list of eight keys; anything else a
//! record carries is not silently dropped, it is not read.
//!
//! Certificate material is never read: a certificate is a name, a certificate file path and a key
//! file path. Whether those files exist, and what is in them, is the caller's business.
//!
//! # Output layout
//!
//! The static document goes to `paths.static` (profile default `config/proxy.yaml`), the routes to
//! `<paths.dynamic>/routes.yaml`, and the TLS document to `<paths.dynamic>/tls.yaml` - unless the
//! deployment asks for `merge_tls`, in which case both are written into the routes document, which
//! is what a proxy that watches one file expects.

use std::fmt::Write as _;

use crate::error::{Error, Finding};
use crate::profile::Profile;
use crate::units::Port;
use crate::value::{Map, Value};

/// Where a deployment writes its documents, when it overrides the profile's layout.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyPaths {
    /// The static document's path.
    pub static_path: Option<String>,
    /// The directory the dynamic documents go in.
    pub dynamic_dir: Option<String>,
    /// The routes document's file name.
    pub routes_file: Option<String>,
    /// The TLS document's file name.
    pub tls_file: Option<String>,
    /// Whether the TLS document is merged into the routes document.
    pub merge_tls: bool,
}

/// A proxy deployment: the static wiring and, optionally, the output layout.
#[derive(Debug, Clone, PartialEq)]
pub struct ProxyDeployment {
    /// The static document, parsed by the caller and emitted unchanged.
    pub static_document: Value,
    /// The output layout, when the deployment overrides the profile's.
    pub paths: Option<ProxyPaths>,
}

impl Default for ProxyDeployment {
    fn default() -> Self {
        Self {
            static_document: Value::Map(Map::new()),
            paths: None,
        }
    }
}

/// One router.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Router {
    /// The router's name.
    pub name: String,
    /// The rule that selects it.
    pub rule: String,
    /// The entrypoints it listens on.
    pub entrypoints: Vec<String>,
    /// The service it forwards to.
    pub service: String,
    /// The middlewares applied, in declared order.
    pub middlewares: Vec<String>,
    /// Whether the router terminates TLS.
    pub tls: bool,
    /// The router's priority, when it declares one.
    pub priority: Option<i64>,
}

/// The header middleware's fields, each optional except the two header maps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeaderRules {
    /// Request headers to set.
    pub custom_request_headers: Vec<(String, String)>,
    /// Response headers to set.
    pub custom_response_headers: Vec<(String, String)>,
    /// The strict-transport-security lifetime in seconds.
    pub sts_seconds: Option<u32>,
    /// Whether the STS header covers subdomains.
    pub sts_include_subdomains: Option<bool>,
    /// Whether the STS header asks for preloading.
    pub sts_preload: Option<bool>,
    /// Whether to send the content-type nosniff header.
    pub content_type_nosniff: Option<bool>,
    /// The referrer policy to send.
    pub referrer_policy: Option<String>,
    /// The frame options value to send.
    pub custom_frame_options_value: Option<String>,
}

/// The middleware kinds the renderer knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MiddlewareKind {
    /// Redirect the request to another scheme.
    RedirectScheme {
        /// The scheme to redirect to.
        scheme: String,
        /// The port to redirect to, when it is not the scheme's default.
        port: Option<Port>,
        /// Whether the redirect is permanent.
        permanent: Option<bool>,
    },
    /// Rewrite the path with a regular expression.
    ReplacePathRegex {
        /// The expression to match.
        regex: String,
        /// The replacement.
        replacement: String,
    },
    /// Set or remove headers.
    Headers(HeaderRules),
    /// Allow only the listed source ranges.
    IpAllowList {
        /// The source ranges.
        source_range: Vec<String>,
    },
    /// Limit the request rate.
    RateLimit {
        /// The average requests per period.
        average: u32,
        /// The burst the limit tolerates.
        burst: u32,
        /// The period, when the record names one.
        period: Option<String>,
    },
    /// A kind this crate does not render, carried so the refusal names it.
    Other(String),
}

/// One middleware, named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedMiddleware {
    /// The middleware's name.
    pub name: String,
    /// What it does.
    pub kind: MiddlewareKind,
}

/// One backend service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceSpec {
    /// The service's name.
    pub name: String,
    /// The server URLs, in declared order.
    pub servers: Vec<String>,
    /// Whether the service passes the host header through.
    pub pass_host_header: bool,
}

/// One certificate, referenced by path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    /// The certificate's name, used by the default-certificate lookup.
    pub name: String,
    /// The certificate file's path.
    pub cert_file: String,
    /// The key file's path.
    pub key_file: String,
    /// The stores the certificate is loaded into.
    pub stores: Vec<String>,
}

/// The TLS block of an ingress.
#[derive(Debug, Clone, PartialEq)]
pub struct TlsSpec {
    /// The certificates, in declared order.
    pub certificates: Vec<Certificate>,
    /// The name of the certificate used when a router names none.
    pub default_certificate: String,
    /// The TLS options, passed through as declared.
    pub options: Option<Value>,
}

/// The ingress block of a purpose record.
#[derive(Debug, Clone, PartialEq)]
pub struct Ingress {
    /// The routers, in declared order.
    pub routers: Vec<Router>,
    /// The middlewares, in declared order.
    pub middlewares: Vec<NamedMiddleware>,
    /// The services, in declared order.
    pub services: Vec<ServiceSpec>,
    /// The TLS block, when the record declares one.
    pub tls: Option<TlsSpec>,
}

/// A purpose record: an identifier and the ingress block it may carry.
#[derive(Debug, Clone, PartialEq)]
pub struct Purpose {
    /// The record identifier, used in a refusal message.
    pub id: String,
    /// The ingress block, when the record carries one.
    pub ingress: Option<Ingress>,
}

/// One rendered file: where it goes and what it holds.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedFile {
    /// The path, relative to the target root.
    pub path: String,
    /// The document.
    pub document: Value,
}

/// The rendered files and what the render observed on the way.
#[derive(Debug, Clone, PartialEq)]
pub struct ProxyRender {
    /// The files, in the order they are written: static, routes, then TLS when it is separate.
    pub files: Vec<RenderedFile>,
    /// Facts the render reported without refusing.
    pub findings: Vec<Finding>,
}

/// Render a proxy configuration.
///
/// # Errors
///
/// [`Error::NoIngress`] when the purpose carries no ingress block; [`Error::DuplicateResource`] for
/// a repeated router, middleware, service or certificate name; [`Error::UnsupportedMiddleware`] for
/// a type the crate does not render; [`Error::UnknownDefaultCertificate`] for a default certificate
/// no record declares; [`Error::UnsafePath`] for an output path that leaves its root.
pub fn render(
    deployment: &ProxyDeployment,
    profile: &Profile,
    purpose: &Purpose,
) -> Result<ProxyRender, Error> {
    let Some(ingress) = purpose.ingress.as_ref() else {
        return Err(Error::NoIngress {
            id: purpose.id.clone(),
        });
    };
    let proxy = &profile.proxy;
    let paths = deployment.paths.clone().unwrap_or_default();
    let static_path = paths
        .static_path
        .unwrap_or_else(|| proxy.static_path.clone());
    let dynamic_dir = paths
        .dynamic_dir
        .unwrap_or_else(|| proxy.dynamic_dir.clone());
    let routes_file = paths
        .routes_file
        .unwrap_or_else(|| proxy.routes_file.clone());
    let tls_file = paths.tls_file.unwrap_or_else(|| proxy.tls_file.clone());
    let static_path = relative_path(&static_path)?;
    let dynamic_dir = relative_path(&dynamic_dir)?;
    let routes_file = relative_path(&routes_file)?;
    let tls_file = relative_path(&tls_file)?;

    let mut routes = build_routes(ingress)?;
    let tls = build_tls(ingress)?;
    let routes_path = format!("{dynamic_dir}/{routes_file}");
    let mut files = vec![RenderedFile {
        path: static_path,
        document: deployment.static_document.clone(),
    }];
    match (tls, paths.merge_tls) {
        (Some(tls), true) => {
            if let (Value::Map(routes_map), Value::Map(tls_map)) = (&mut routes, tls) {
                for (key, value) in tls_map.iter() {
                    routes_map.set(key, value.clone());
                }
            }
            files.push(RenderedFile {
                path: routes_path,
                document: routes,
            });
        }
        (Some(tls), false) => {
            files.push(RenderedFile {
                path: routes_path,
                document: routes,
            });
            files.push(RenderedFile {
                path: format!("{dynamic_dir}/{tls_file}"),
                document: tls,
            });
        }
        (None, _) => files.push(RenderedFile {
            path: routes_path,
            document: routes,
        }),
    }
    Ok(ProxyRender {
        files,
        findings: Vec::new(),
    })
}

fn relative_path(path: &str) -> Result<String, Error> {
    let refused = || Error::UnsafePath {
        path: path.to_owned(),
    };
    if path.is_empty() || path.starts_with('/') || path.contains(['"', '\\', '\n', '\r']) {
        return Err(refused());
    }
    if path
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(refused());
    }
    Ok(path.to_owned())
}

fn build_routes(ingress: &Ingress) -> Result<Value, Error> {
    let mut routers = Map::new();
    for router in &ingress.routers {
        let mut entry = Map::new();
        entry.set("rule", router.rule.as_str());
        entry.set(
            "entryPoints",
            Value::Seq(
                router
                    .entrypoints
                    .iter()
                    .map(|point| Value::str(point.as_str()))
                    .collect(),
            ),
        );
        if !router.middlewares.is_empty() {
            entry.set(
                "middlewares",
                Value::Seq(
                    router
                        .middlewares
                        .iter()
                        .map(|name| Value::str(name.as_str()))
                        .collect(),
                ),
            );
        }
        entry.set("service", router.service.as_str());
        if router.tls {
            entry.set("tls", Value::Map(Map::new()));
        }
        if let Some(priority) = router.priority {
            entry.set(
                "priority",
                Value::Number(crate::value::Number::int(priority)),
            );
        }
        routers.insert("router", router.name.as_str(), Value::Map(entry))?;
    }

    let mut middlewares = Map::new();
    for middleware in &ingress.middlewares {
        let body = middleware_body(middleware)?;
        middlewares.insert("middleware", middleware.name.as_str(), body)?;
    }

    let mut services = Map::new();
    for service in &ingress.services {
        let mut body = Map::new();
        if service.pass_host_header {
            body.set("passHostHeader", true);
        }
        body.set(
            "servers",
            Value::Seq(
                service
                    .servers
                    .iter()
                    .map(|url| {
                        let mut server = Map::new();
                        server.set("url", url.as_str());
                        Value::Map(server)
                    })
                    .collect(),
            ),
        );
        let mut load_balancer = Map::new();
        load_balancer.set("loadBalancer", Value::Map(body));
        services.insert("service", service.name.as_str(), Value::Map(load_balancer))?;
    }

    let mut http = Map::new();
    http.set("routers", Value::Map(routers));
    http.set("services", Value::Map(services));
    if !middlewares.is_empty() {
        http.set("middlewares", Value::Map(middlewares));
    }
    let mut document = Map::new();
    document.set("http", Value::Map(http));
    Ok(Value::Map(document))
}

fn middleware_body(middleware: &NamedMiddleware) -> Result<Value, Error> {
    let mut wrapper = Map::new();
    match &middleware.kind {
        MiddlewareKind::RedirectScheme {
            scheme,
            port,
            permanent,
        } => {
            let mut body = Map::new();
            body.set("scheme", scheme.as_str());
            if let Some(port) = port {
                body.set(
                    "port",
                    Value::Number(crate::value::Number::int(i64::from(port.get()))),
                );
            }
            if let Some(permanent) = permanent {
                body.set("permanent", *permanent);
            }
            wrapper.set("redirectScheme", Value::Map(body));
        }
        MiddlewareKind::ReplacePathRegex { regex, replacement } => {
            let mut body = Map::new();
            body.set("regex", regex.as_str());
            body.set("replacement", replacement.as_str());
            wrapper.set("replacePathRegex", Value::Map(body));
        }
        MiddlewareKind::Headers(rules) => {
            let mut body = Map::new();
            if !rules.custom_request_headers.is_empty() {
                body.set(
                    "customRequestHeaders",
                    headers_document(&rules.custom_request_headers),
                );
            }
            if !rules.custom_response_headers.is_empty() {
                body.set(
                    "customResponseHeaders",
                    headers_document(&rules.custom_response_headers),
                );
            }
            if let Some(seconds) = rules.sts_seconds {
                body.set(
                    "stsSeconds",
                    Value::Number(crate::value::Number::int(i64::from(seconds))),
                );
            }
            if let Some(value) = rules.sts_include_subdomains {
                body.set("stsIncludeSubdomains", value);
            }
            if let Some(value) = rules.sts_preload {
                body.set("stsPreload", value);
            }
            if let Some(value) = rules.content_type_nosniff {
                body.set("contentTypeNosniff", value);
            }
            if let Some(value) = rules.referrer_policy.as_deref() {
                body.set("referrerPolicy", value);
            }
            if let Some(value) = rules.custom_frame_options_value.as_deref() {
                body.set("customFrameOptionsValue", value);
            }
            wrapper.set("headers", Value::Map(body));
        }
        MiddlewareKind::IpAllowList { source_range } => {
            let mut body = Map::new();
            body.set(
                "sourceRange",
                Value::Seq(
                    source_range
                        .iter()
                        .map(|range| Value::str(range.as_str()))
                        .collect(),
                ),
            );
            wrapper.set("ipAllowList", Value::Map(body));
        }
        MiddlewareKind::RateLimit {
            average,
            burst,
            period,
        } => {
            let mut body = Map::new();
            body.set(
                "average",
                Value::Number(crate::value::Number::int(i64::from(*average))),
            );
            body.set(
                "burst",
                Value::Number(crate::value::Number::int(i64::from(*burst))),
            );
            if let Some(period) = period.as_deref() {
                body.set("period", period);
            }
            wrapper.set("rateLimit", Value::Map(body));
        }
        MiddlewareKind::Other(kind) => {
            return Err(Error::UnsupportedMiddleware {
                name: middleware.name.clone(),
                kind: kind.clone(),
            });
        }
    }
    Ok(Value::Map(wrapper))
}

fn headers_document(pairs: &[(String, String)]) -> Value {
    let mut map = Map::new();
    for (name, value) in pairs {
        map.set(name.as_str(), value.as_str());
    }
    Value::Map(map)
}

fn build_tls(ingress: &Ingress) -> Result<Option<Value>, Error> {
    let Some(tls) = ingress.tls.as_ref() else {
        return Ok(None);
    };
    let mut certificates = Vec::new();
    let mut names: Map = Map::new();
    for certificate in &tls.certificates {
        let mut entry = Map::new();
        entry.set("certFile", certificate.cert_file.as_str());
        entry.set("keyFile", certificate.key_file.as_str());
        if !certificate.stores.is_empty() {
            entry.set(
                "stores",
                Value::Seq(
                    certificate
                        .stores
                        .iter()
                        .map(|store| Value::str(store.as_str()))
                        .collect(),
                ),
            );
        }
        names.insert(
            "certificate",
            certificate.name.as_str(),
            Value::Map(entry.clone()),
        )?;
        certificates.push(Value::Map(entry));
    }
    let Some(default) = names.get(&tls.default_certificate).cloned() else {
        return Err(Error::UnknownDefaultCertificate {
            name: tls.default_certificate.clone(),
        });
    };
    let mut default_certificate = Map::new();
    if let Some(entry) = default.as_map() {
        if let Some(cert_file) = entry.get("certFile") {
            default_certificate.set("certFile", cert_file.clone());
        }
        if let Some(key_file) = entry.get("keyFile") {
            default_certificate.set("keyFile", key_file.clone());
        }
    }
    let mut store = Map::new();
    store.set("defaultCertificate", Value::Map(default_certificate));
    let mut stores = Map::new();
    stores.set("default", Value::Map(store));

    let mut document = Map::new();
    document.set("certificates", Value::Seq(certificates));
    document.set("stores", Value::Map(stores));
    if let Some(options) = tls.options.clone() {
        document.set("options", options);
    }
    let mut wrapper = Map::new();
    wrapper.set("tls", Value::Map(document));
    Ok(Some(Value::Map(wrapper)))
}

/// Every rendered document as the YAML subset writer would print it, for a caller that writes files.
///
/// # Errors
///
/// [`Error::Json`] when a document is not a mapping.
pub fn dump_all(files: &[RenderedFile]) -> Result<Vec<(String, String)>, Error> {
    let mut out = Vec::new();
    for file in files {
        let mut text = crate::yaml::dump(&file.document)?;
        if !text.ends_with('\n') {
            let _ = writeln!(text);
        }
        out.push((file.path.clone(), text));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{
        Ingress, MiddlewareKind, NamedMiddleware, ProxyDeployment, ProxyPaths, Purpose, Router,
        ServiceSpec, relative_path, render,
    };
    use crate::profile::Profile;
    use crate::value::{Map, Value};

    fn ingress() -> Ingress {
        Ingress {
            routers: vec![Router {
                name: "web".to_owned(),
                rule: "Host(`a.example.test`)".to_owned(),
                entrypoints: vec!["websecure".to_owned()],
                service: "portal".to_owned(),
                middlewares: Vec::new(),
                tls: true,
                priority: Some(10),
            }],
            middlewares: Vec::new(),
            services: vec![ServiceSpec {
                name: "portal".to_owned(),
                servers: vec!["http://127.0.0.1:8008".to_owned()],
                pass_host_header: true,
            }],
            tls: None,
        }
    }

    #[test]
    fn a_router_emits_its_fields_in_a_fixed_order() {
        let deployment = ProxyDeployment::default();
        let render = render(
            &deployment,
            &Profile::default(),
            &Purpose {
                id: "p".to_owned(),
                ingress: Some(ingress()),
            },
        )
        .expect("a render");
        let routes = &render.files.get(1).expect("routes").document;
        let http = routes
            .as_map()
            .and_then(|map| map.get("http"))
            .and_then(Value::as_map);
        let routers = http
            .and_then(|map| map.get("routers"))
            .and_then(Value::as_map);
        let keys: Vec<&str> = routers
            .and_then(|map| map.get("web"))
            .and_then(Value::as_map)
            .map(|map| map.keys().collect())
            .unwrap_or_default();
        assert_eq!(keys, ["rule", "entryPoints", "service", "tls", "priority"]);
    }

    #[test]
    fn a_merged_tls_document_lands_in_the_routes_file() {
        let deployment = ProxyDeployment {
            static_document: Value::Map(Map::new()),
            paths: Some(ProxyPaths {
                merge_tls: true,
                ..ProxyPaths::default()
            }),
        };
        let mut ingress = ingress();
        ingress.tls = Some(super::TlsSpec {
            certificates: vec![super::Certificate {
                name: "wildcard".to_owned(),
                cert_file: "/certs/fullchain.pem".to_owned(),
                key_file: "/certs/key.pem".to_owned(),
                stores: vec!["default".to_owned()],
            }],
            default_certificate: "wildcard".to_owned(),
            options: None,
        });
        let render = render(
            &deployment,
            &Profile::default(),
            &Purpose {
                id: "p".to_owned(),
                ingress: Some(ingress),
            },
        )
        .expect("a render");
        assert_eq!(render.files.len(), 2);
        assert!(
            render
                .files
                .get(1)
                .and_then(|file| file.document.as_map())
                .and_then(|map| map.get("tls"))
                .is_some()
        );
    }

    #[test]
    fn an_unknown_middleware_kind_is_refused() {
        let mut ingress = ingress();
        ingress.middlewares = vec![NamedMiddleware {
            name: "odd".to_owned(),
            kind: MiddlewareKind::Other("compress".to_owned()),
        }];
        let refused = render(
            &ProxyDeployment::default(),
            &Profile::default(),
            &Purpose {
                id: "p".to_owned(),
                ingress: Some(ingress),
            },
        )
        .expect_err("an unknown middleware");
        assert_eq!(refused.code(), "unsupported-middleware");
    }

    #[test]
    fn a_path_that_climbs_out_of_its_root_is_refused() {
        assert_eq!(
            relative_path("../etc/passwd")
                .expect_err("a climbing path")
                .code(),
            "unsafe-path"
        );
        assert!(relative_path("/etc/passwd").is_err());
    }
}
