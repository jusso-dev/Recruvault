pub mod handlers;
mod meta;
pub mod middleware;
pub mod shell;

pub use meta::{RequestMeta, api_csrf, capture_request_meta, client_ip};

/// Reads a JSON body into a plain `Deserialize` type: WebAuthn payloads and key forms whose
/// shapes come from outside the app and don't fit a `#[laravel::input]` struct.
pub fn decode<T: serde::de::DeserializeOwned>(body: serde_json::Value) -> laravel::Result<T> {
    serde_json::from_value(body).map_err(|_| laravel::abort_with(422, "The request body is malformed."))
}
