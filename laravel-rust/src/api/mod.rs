//! The v1 REST API, shared by integrations and the MCP server. Callers authenticate with an API key
//! or, from the browser, the session with an unlocked vault. Errors keep the TypeScript API's
//! `{"error": "..."}` shape and status codes.

pub mod keys;
pub mod openapi;
pub mod scopes;

use laravel::prelude::*;
use serde_json::json;

use crate::access::guards::{self, CandidateContext, OrgContext};
use crate::access::rbac::Permission;
use crate::crypto::unlock;
use crate::models::User;

/// Converts any error into the API's JSON error body, keeping its status. Throttled requests
/// carry `Retry-After`.
pub fn error_response(error: laravel::Error) -> Response {
    let status = error.status();
    let message = if status.is_server_error() {
        "Internal server error.".to_owned()
    } else {
        error.to_string()
    };
    let mut body = json!({ "error": message });
    let retry = error
        .downcast_ref::<laravel::rate_limit::TooManyAttempts>()
        .map(|t| t.retry_after().as_secs().max(1));
    if let Some(seconds) = retry {
        body["retryAfterSeconds"] = json!(seconds);
    }

    let mut response = (status, Json(body)).into_response();
    if let Some(seconds) = retry
        && let Ok(value) = seconds.to_string().parse()
    {
        response.headers_mut().insert("retry-after", value);
    }
    response
}

pub type ApiResult = Result<Response, Response>;

pub trait IntoApi<T> {
    fn api(self) -> Result<T, Response>;
}

impl<T> IntoApi<T> for laravel::Result<T> {
    fn api(self) -> Result<T, Response> {
        self.map_err(error_response)
    }
}

pub fn ok(value: serde_json::Value) -> ApiResult {
    Ok(Json(value).into_response())
}

pub fn created(value: serde_json::Value) -> ApiResult {
    Ok((StatusCode::CREATED, Json(value)).into_response())
}

pub fn bad_request(message: &str) -> Response {
    error_response(laravel::abort_with(400, message))
}

/// The organisation caller and, when the caller used a key, its ID.
pub struct OrgCaller {
    pub ctx: OrgContext,
    pub key_id: Option<laravel::str::Uuid>,
    /// The key's delegated customer key; a session caller reads its own unlock instead.
    pub crk: Option<Vec<u8>>,
}

pub struct CandidateCaller {
    pub ctx: CandidateContext,
    pub key_id: Option<laravel::str::Uuid>,
}

/// Resolves the organisation caller. Every route names the scope it needs; a browser session
/// needs an enrolled, unlocked vault, like a key needs its delegation.
pub async fn org_caller(request: &Request, permission: Option<Permission>, scope: &str) -> laravel::Result<OrgCaller> {
    if let Some(token) = keys::bearer(request.header("authorization"))? {
        let (ctx, key) = keys::org_caller(&token, permission, scope).await?;
        return Ok(OrgCaller {
            ctx,
            key_id: Some(key.key_id),
            crk: Some(key.crk),
        });
    }

    let user: Option<User> = request.user().await?;
    let ctx = guards::require_org(user.as_ref(), permission).await?;
    if unlock::read_unlocked_customer_key("organisation", ctx.org_id)
        .await?
        .is_none()
    {
        return Err(laravel::abort_with(403, "Encryption enrollment is required."));
    }
    keys::enforce_budget(None, &ctx.user_id, Some(ctx.org_id), scope).await?;
    Ok(OrgCaller {
        ctx,
        key_id: None,
        crk: None,
    })
}

pub async fn candidate_caller(request: &Request, scope: &str) -> laravel::Result<CandidateCaller> {
    if let Some(token) = keys::bearer(request.header("authorization"))? {
        let (ctx, key) = keys::candidate_caller(&token, scope).await?;
        return Ok(CandidateCaller {
            ctx,
            key_id: Some(key.key_id),
        });
    }

    let user: Option<User> = request.user().await?;
    let ctx = guards::require_candidate(user.as_ref()).await?;
    if unlock::read_unlocked_customer_key("candidate", ctx.candidate_account_id)
        .await?
        .is_none()
    {
        return Err(laravel::abort_with(403, "Encryption enrollment is required."));
    }
    keys::enforce_budget(None, &ctx.user_id, None, scope).await?;
    Ok(CandidateCaller { ctx, key_id: None })
}
