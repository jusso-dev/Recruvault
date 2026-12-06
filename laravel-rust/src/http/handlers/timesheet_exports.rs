//! Approved-hours CSV for one period: contractor, role, period, quantity, approver, approved at.
//! For import into the agency's payroll or invoicing system; it never carries rates.

use laravel::prelude::*;
use laravel::time::civil::Date;
use serde_json::json;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::timesheets;
use crate::models::User;

#[laravel::query]
pub struct ExportQuery {
    pub period: Option<Date>,
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

pub async fn show(
    Authenticated(user): Authenticated<User>,
    Query(query): Query<ExportQuery>,
) -> laravel::Result<Response> {
    let ctx = match guards::require_org(Some(&user), Some(Permission::ExportData)).await {
        Ok(ctx) => ctx,
        Err(e) => return Ok(error(StatusCode::FORBIDDEN, e.to_string())),
    };
    // A locked vault is a state the user can fix, not a server error...
    if let Err(e) = guards::require_unlocked_org(Some(&user), Some(Permission::ExportData)).await {
        return Ok(error(StatusCode::CONFLICT, e.to_string()));
    }
    let Some(end) = query.period else {
        return Ok(error(StatusCode::UNPROCESSABLE_ENTITY, "Choose a period to export."));
    };
    let csv = timesheets::approved_csv(&ctx, end).await?;

    let mut response = csv.into_response();
    let headers = response.headers_mut();
    headers.insert("content-type", "text/csv; charset=utf-8".parse().expect("valid header"));
    headers.insert("cache-control", "private, no-store".parse().expect("valid header"));
    if let Ok(value) = format!("attachment; filename=\"approved-timesheets-{end}.csv\"").parse() {
        headers.insert("content-disposition", value);
    }
    Ok(response)
}
