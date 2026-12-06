//! `/api/v1/placements`: placement compliance records and their margin schedules. Money is
//! integer cents and percentages are basis points. Recruiters reach their own roles' placements,
//! owners and admins every placement, compliance reads only, and reviewers none.

use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::civil::Date;
use serde::Deserialize;
use serde_json::json;

use crate::api::{self, ApiResult, IntoApi, bad_request, created, ok};
use crate::domain::placements::{self, PlacementInput};

fn parse_id(raw: &str) -> Result<Uuid, Response> {
    raw.parse()
        .map_err(|_| api::error_response(laravel::abort_with(404, "Placement not found.")))
}

fn body<T: for<'de> Deserialize<'de>>(request: &Request) -> Result<T, Response> {
    let value = request
        .json::<serde_json::Value>()
        .map_err(|_| bad_request("Invalid JSON body."))?;
    serde_json::from_value(value).map_err(|_| bad_request("Invalid JSON body."))
}

pub async fn index(request: Request) -> ApiResult {
    let caller = api::org_caller(&request, None, "placements:read").await.api()?;
    placements::require_viewer(&caller.ctx).api()?;
    let rows: Vec<serde_json::Value> = placements::visible(&caller.ctx)
        .await
        .api()?
        .iter()
        .map(|item| {
            let mut row = placements::summary_json(&item.placement);
            row["requestId"] = json!(item.request_id);
            row["roleTitle"] = json!(item.role_title);
            row
        })
        .collect();
    ok(json!({ "placements": rows }))
}

pub async fn show(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, None, "placements:read").await.api()?;
    let access = placements::load(&caller.ctx, parse_id(&id)?).await.api()?;
    let steps = placements::steps_for(access.placement.id).await.api()?;
    let mut placement = placements::summary_json(&access.placement);
    placement["requestId"] = json!(access.request.id);
    placement["marginSteps"] = json!(steps);
    ok(json!({ "placement": placement }))
}

pub async fn update(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, None, "placements:write").await.api()?;
    let id = parse_id(&id)?;
    let input: PlacementInput = body(&request)?;
    let placement = placements::update(&caller.ctx, id, input).await.api()?;
    ok(json!({ "placement": placements::summary_json(&placement) }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StepBody {
    effective_on: Date,
    margin_basis_points: i32,
}

pub async fn store_step(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, None, "placements:write").await.api()?;
    let id = parse_id(&id)?;
    let input: StepBody = body(&request)?;
    let step = placements::add_step(&caller.ctx, id, input.effective_on, input.margin_basis_points)
        .await
        .api()?;
    created(json!({ "marginStep": step }))
}

/// Confirms a margin step has been applied.
pub async fn update_step(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, None, "placements:write").await.api()?;
    let id = parse_id(&id)?;
    placements::confirm_step(&caller.ctx, id).await.api()?;
    ok(json!({ "id": id, "status": "applied" }))
}
