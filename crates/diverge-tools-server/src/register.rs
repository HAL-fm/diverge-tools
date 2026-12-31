//! `POST /register`: the arguments of the one registration, and what the tool asks for (nothing).
//!
//! The image takes no arguments that change what it can do, so registration is a formality it still
//! performs honestly: it refuses a member it does not know rather than ignoring it, so a declaration
//! that misspells one is a start error rather than a tool that silently runs with defaults.

use std::sync::OnceLock;

use axum::Json;
use axum::http::StatusCode;
use diverge_sdk::container_proxy::inside::register::response::Response;
use serde_json::{Value, json};

/// The arguments of the one registration, once it has happened.
static REGISTERED: OnceLock<Value> = OnceLock::new();

/// The arguments a declaration may carry. The image reads none of them; each is accepted so that a
/// shared tool declaration does not fail here, and refused if it is of the wrong shape.
const MEMBERS: [&str; 1] = ["label"];

/// `POST /register`: a member the image does not know, or a value of the wrong type, is `400` and
/// names it; a second registration is `409`; otherwise `200` with nothing asked for.
///
/// The body is read as a whole JSON object rather than as the SDK's registration envelope: what the
/// proxy sends about the template, the image and the kind is the proxy's business, and this image
/// judges only `arguments`, which is the one part the contract says belongs to the image.
pub async fn register(
    Json(request): Json<Value>,
) -> Result<(StatusCode, Json<Response>), (StatusCode, Json<Value>)> {
    let arguments = match request.get("arguments") {
        None | Some(Value::Null) => Value::Object(serde_json::Map::new()),
        Some(value) => value.clone(),
    };
    let Some(object) = arguments.as_object() else {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({
                "kind": "arguments",
                "error": "the arguments must be a JSON object",
            })),
        ));
    };
    for (key, value) in object {
        if !MEMBERS.contains(&key.as_str()) {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "kind": "arguments",
                    "error": format!("the image takes no argument named '{key}'"),
                })),
            ));
        }
        if !value.is_string() {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "kind": "arguments",
                    "error": format!("'{key}' must be a string"),
                })),
            ));
        }
    }
    if REGISTERED.set(arguments).is_err() {
        return Err((
            StatusCode::CONFLICT,
            Json(json!({
                "kind": "registration",
                "error": "this tool is already registered",
            })),
        ));
    }
    Ok((StatusCode::OK, Json(Response::default())))
}
