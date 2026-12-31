//! `diverge-tools-server`: the workspace's pure transforms, served as a Diverge tool.
//!
//! Three crates of this workspace are exposed over MCP, and only ones whose whole contract is a
//! value in and a value out: canonical bytes and their digest, redaction of a text, and the
//! classification of one identifier against a registry the caller supplies. None of them reads a
//! clock, a file, a socket or an environment, so the container needs no mounts, no network and no
//! configuration to be correct - which is the property the rest of the workspace was built for, and
//! this image is the thinnest possible way to put it in front of an agent.
//!
//! The program serves `POST /register` and `/mcp`, on the loopback port the proxy beside it dials.

mod register;
mod server;
mod tools;

use std::io::Write as _;
use std::sync::Arc;

use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};

use crate::server::Server;

fn main() {
    let mut arguments = std::env::args_os().skip(1);
    match (arguments.next(), arguments.next()) {
        (None, None) => {}
        (Some(argument), None) if argument == "--version" => {
            let _ = writeln!(
                std::io::stdout(),
                "diverge-tools-server {}",
                env!("CARGO_PKG_VERSION")
            );
            return;
        }
        _ => {
            let _ = writeln!(std::io::stderr(), "usage: diverge-tools-server [--version]");
            std::process::exit(2);
        }
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "the runtime could not be built: {error}");
            std::process::exit(1);
        }
    };
    runtime.block_on(serve());
}

/// The router: registration and the MCP server, sharing one server value.
pub fn router(server: Server) -> axum::Router {
    // No session ends for being idle: the only caller is the proxy beside this program, which
    // keeps one session for the container's life.
    let mut sessions = LocalSessionManager::default();
    sessions.session_config.keep_alive = None;
    sessions.session_config.init_timeout = None;
    let mcp = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(sessions),
        StreamableHttpServerConfig::default(),
    );
    axum::Router::new()
        .route("/register", axum::routing::post(register::register))
        .nest_service("/mcp", mcp)
}

async fn serve() {
    let port = diverge_sdk::container_proxy::inside::port();
    let listener = match tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await
    {
        Ok(listener) => listener,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "the port could not be bound: {error}");
            std::process::exit(1);
        }
    };
    if let Err(error) = axum::serve(listener, router(Server)).await {
        let _ = writeln!(
            std::io::stderr(),
            "the server stopped unexpectedly: {error}"
        );
        std::process::exit(1);
    }
}
