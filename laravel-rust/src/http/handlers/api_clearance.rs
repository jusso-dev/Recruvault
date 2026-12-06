//! `/api/v1`: the job seeker's self-declared clearance record, and a role's clearance requirement
//! and sponsorability.

use laravel::prelude::*;
use laravel::str::Uuid;
use serde::Deserialize;
use serde_json::json;

use crate::access::guards::{CandidateContext, UnlockedVault};
use crate::access::rbac::Permission;
use crate::api::{self, ApiResult, IntoApi, bad_request, ok};
use crate::crypto::{keys, unlock};
use crate::domain::clearance::{self, RecordInput};
use crate::domain::review::can_manage_request;
use crate::models::JobRequest;

/// The seeker and the key that opens their record: a key's own delegation, or the session's unlock.
async fn candidate_with_key(request: &Request, scope: &str) -> laravel::Result<(CandidateContext, UnlockedVault)> {
    let (ctx, crk) = match api::keys::bearer(request.header("authorization"))? {
        Some(token) => {
            let (ctx, key) = api::keys::candidate_caller(&token, scope).await?;
            (ctx, key.crk)
        }
        None => {
            let caller = api::candidate_caller(request, scope).await?;
            let crk = unlock::read_unlocked_customer_key("candidate", caller.ctx.candidate_account_id)
                .await?
                .ok_or_else(|| laravel::abort_with(403, "Encryption enrollment is required."))?;
            (caller.ctx, crk)
        }
    };
    let vault = keys::active_vault("candidate", ctx.candidate_account_id)
        .await?
        .ok_or_else(|| laravel::abort_with(403, "Encryption enrollment is required."))?;
    Ok((
        ctx,
        UnlockedVault {
            crk,
            vault_key_id: vault.id,
            vault_version: vault.version,
        },
    ))
}

pub async fn show(request: Request) -> ApiResult {
    let (ctx, vault) = candidate_with_key(&request, "profile:read").await.api()?;
    let record = clearance::load(ctx.candidate_account_id, vault.crk).await.api()?;
    ok(json!({ "clearance": record }))
}

pub async fn update(request: Request) -> ApiResult {
    let (ctx, vault) = candidate_with_key(&request, "profile:write").await.api()?;
    let input: RecordInput = serde_json::from_value(
        request
            .json::<serde_json::Value>()
            .map_err(|_| bad_request("Invalid JSON body."))?,
    )
    .map_err(|_| bad_request("Invalid clearance record. Check level, status, sponsorType and dates (YYYY-MM-DD)."))?;
    clearance::save(&ctx, &vault, input).await.api()?;
    let record = clearance::load(ctx.candidate_account_id, vault.crk).await.api()?;
    ok(json!({ "clearance": record }))
}

async fn managed_role(request: &Request, raw_id: &str, scope: &str) -> Result<(api::OrgCaller, JobRequest), Response> {
    let caller = api::org_caller(request, Some(Permission::RequestsCreate), scope)
        .await
        .api()?;
    let not_found = || api::error_response(laravel::abort_with(404, "Request not found."));
    let id: Uuid = raw_id.parse().map_err(|_| not_found())?;
    let role = JobRequest::find(id)
        .await
        .api()?
        .filter(|r| r.org_id == caller.ctx.org_id && can_manage_request(&caller.ctx, &r.created_by))
        .ok_or_else(not_found)?;
    Ok((caller, role))
}

pub async fn show_requirement(Params(id): Params<String>, request: Request) -> ApiResult {
    let (_, role) = managed_role(&request, &id, "roles:read").await?;
    ok(json!({ "id": role.id, "clearance": clearance::requirement(&role) }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequirementBody {
    required: Option<String>,
    #[serde(default = "no_sponsor")]
    sponsor: String,
}

fn no_sponsor() -> String {
    "none".into()
}

pub async fn update_requirement(Params(id): Params<String>, request: Request) -> ApiResult {
    let (caller, role) = managed_role(&request, &id, "roles:write").await?;
    let input: RequirementBody = serde_json::from_value(
        request
            .json::<serde_json::Value>()
            .map_err(|_| bad_request("Invalid JSON body."))?,
    )
    .map_err(|_| bad_request("Invalid JSON body."))?;
    clearance::set_requirement(&caller.ctx, role.id, input.required.as_deref(), &input.sponsor)
        .await
        .api()?;
    let role = JobRequest::find(role.id)
        .await
        .api()?
        .ok_or_else(|| api::error_response(laravel::abort_with(404, "Request not found.")))?;
    ok(json!({ "id": role.id, "clearance": clearance::requirement(&role) }))
}
