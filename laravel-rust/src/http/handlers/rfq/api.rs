//! `/api/v1`: a role's RFQ details and a candidate's pricing pack. Response text stays in the
//! browser workspace, behind the organisation's unlocked key.

use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::json;

use crate::access::rbac::Permission;
use crate::api::{self, ApiResult, IntoApi, bad_request, ok};
use crate::domain::review::{assert_submission_access, can_manage_request};
use crate::domain::rfq::{self, PricingInput, RfqDetails, RfqInput};
use crate::models::JobRequest;

fn parse_id(raw: &str, what: &str) -> Result<Uuid, Response> {
    raw.parse()
        .map_err(|_| api::error_response(laravel::abort_with(404, format!("{what} not found."))))
}

fn not_found(what: &str) -> Response {
    api::error_response(laravel::abort_with(404, format!("{what} not found.")))
}

pub async fn show(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::RequestsCreate), "roles:read")
        .await
        .api()?;
    let id = parse_id(&id, "Request")?;
    JobRequest::find(id)
        .await
        .api()?
        .filter(|r| r.org_id == caller.ctx.org_id && can_manage_request(&caller.ctx, &r.created_by))
        .ok_or_else(|| not_found("Request"))?;
    let detail = rfq::find(&caller.ctx, id)
        .await
        .api()?
        .ok_or_else(|| not_found("RFQ"))?;
    let used = rfq::slots_used(id).await.api()?;
    ok(json!({ "rfq": rfq::present(&detail, used).api()? }))
}

pub async fn update(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::RequestsCreate), "roles:write")
        .await
        .api()?;
    let id = parse_id(&id, "Request")?;
    let input: RfqInput = request
        .json::<serde_json::Value>()
        .ok()
        .and_then(|v| serde_json::from_value(v).ok())
        .ok_or_else(|| bad_request("Invalid JSON body."))?;
    rfq::save(&caller.ctx, id, RfqDetails::parse(input).api()?)
        .await
        .api()?;
    let detail = rfq::find(&caller.ctx, id)
        .await
        .api()?
        .ok_or_else(|| not_found("RFQ"))?;
    let used = rfq::slots_used(id).await.api()?;
    ok(json!({ "rfq": rfq::present(&detail, used).api()? }))
}

pub async fn show_pricing(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, None, "submissions:read").await.api()?;
    let id = parse_id(&id, "Submission")?;
    assert_submission_access(&caller.ctx, id).await.api()?;
    let pricing = rfq::pricing(id).await.api()?.ok_or_else(|| not_found("Pricing"))?;
    ok(json!({ "pricing": rfq::present_pricing(&pricing) }))
}

pub async fn update_pricing(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::RequestsCreate), "submissions:write")
        .await
        .api()?;
    let id = parse_id(&id, "Submission")?;
    let body: serde_json::Value = request.json().map_err(|_| bad_request("Invalid JSON body."))?;
    let text = |key: &str| match &body[key] {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    let input = PricingInput {
        pay_rate: text("payRate").unwrap_or_default(),
        rate_unit: text("rateUnit"),
        margin_kind: text("marginKind").unwrap_or_default(),
        margin_value: text("marginValue").unwrap_or_default(),
        gst_note: text("gstNote"),
        engagement_end: text("engagementEnd"),
    };
    let pricing = rfq::save_pricing(&caller.ctx, id, input).await.api()?;
    if let Some(shared) = body["sharedWithCandidate"].as_bool() {
        rfq::share_pricing(&caller.ctx, id, shared).await.api()?;
    }
    let pricing = rfq::pricing(id).await.api()?.unwrap_or(pricing);
    ok(json!({ "pricing": rfq::present_pricing(&pricing) }))
}
