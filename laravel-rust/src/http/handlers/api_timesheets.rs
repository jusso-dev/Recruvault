//! `/api/v1` timesheets: the organisation's approval status, and the contractor's own entry and
//! submission. Quantities only; never rates.

use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::civil::Date;
use serde::Deserialize;
use serde_json::json;

use crate::access::rbac::Permission;
use crate::api::{self, ApiResult, IntoApi, bad_request, created, ok};
use crate::domain::timesheets::{self, DayInput};

pub async fn index(request: Request) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::ExportData), "timesheets:read")
        .await
        .api()?;
    let period = match url::form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes())
        .find(|(key, _)| key == "period")
    {
        Some((_, value)) => Some(value.parse::<Date>().map_err(|_| bad_request("Invalid period."))?),
        None => None,
    };
    let rows = timesheets::org_status(&caller.ctx, period).await.api()?;
    ok(json!({ "timesheets": rows }))
}

pub async fn my_index(request: Request) -> ApiResult {
    let caller = api::candidate_caller(&request, "timesheets:write").await.api()?;
    let placements = timesheets::candidate_overview(&caller.ctx).await.api()?;
    ok(json!({ "placements": placements }))
}

#[derive(Deserialize)]
struct DayBody {
    date: Date,
    quantity: f64,
    note: Option<String>,
}

#[derive(Deserialize)]
struct SaveBody {
    #[serde(default)]
    days: Vec<DayBody>,
}

fn parse_path(setup: &str, end: &str) -> Result<(Uuid, Date), Response> {
    let not_found = || api::error_response(laravel::abort_with(404, "Timesheet not found."));
    Ok((
        setup.parse().map_err(|_| not_found())?,
        end.parse().map_err(|_| not_found())?,
    ))
}

pub async fn my_store(Params((setup, end)): Params<(String, String)>, request: Request) -> ApiResult {
    let caller = api::candidate_caller(&request, "timesheets:write").await.api()?;
    let (setup_id, end) = parse_path(&setup, &end)?;
    let body: SaveBody = serde_json::from_value(
        request
            .json::<serde_json::Value>()
            .map_err(|_| bad_request("Invalid JSON body."))?,
    )
    .map_err(|_| bad_request("Invalid JSON body."))?;
    if body.days.len() > 7 {
        return Err(bad_request("A period has at most seven days."));
    }
    let days: Vec<DayInput> = body
        .days
        .into_iter()
        .map(|d| DayInput {
            date: d.date,
            quantity: d.quantity,
            note: d.note,
        })
        .collect();
    let sheet = timesheets::save_draft(&caller.ctx, setup_id, end, &days).await.api()?;
    created(json!({ "id": sheet.id, "revision": sheet.revision, "status": sheet.status, "total": sheet.total }))
}

pub async fn my_submit(Params((setup, end)): Params<(String, String)>, request: Request) -> ApiResult {
    let caller = api::candidate_caller(&request, "timesheets:write").await.api()?;
    let (setup_id, end) = parse_path(&setup, &end)?;
    let sheet = timesheets::submit(&caller.ctx, setup_id, end).await.api()?;
    ok(json!({ "id": sheet.id, "revision": sheet.revision, "status": sheet.status, "total": sheet.total }))
}
