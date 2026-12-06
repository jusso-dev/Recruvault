//! The compliance export of active placements as CSV: an audited action for owners, admins and
//! compliance.

use laravel::prelude::*;
use serde_json::json;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::domain::placements;
use crate::http::RequestMeta;
use crate::http::handlers::exports::csv_cell;
use crate::models::{ActorType, User};

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

pub async fn show(Authenticated(user): Authenticated<User>) -> laravel::Result<Response> {
    let ctx = match guards::require_org(Some(&user), Some(Permission::ExportData)).await {
        Ok(ctx) if placements::can_export(&ctx) => ctx,
        Ok(_) => return Ok(error(StatusCode::FORBIDDEN, "Your role does not allow this action.")),
        Err(e) => return Ok(error(StatusCode::FORBIDDEN, e.to_string())),
    };
    if let Err(e) = guards::require_unlocked_org(Some(&user), Some(Permission::ExportData)).await {
        return Ok(error(StatusCode::CONFLICT, e.to_string()));
    }

    let rows = placements::export_rows(&ctx).await?;
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            "export.placements.csv",
            "organisation",
            Some(&ctx.org_id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await?;

    let body = rows
        .iter()
        .map(|row| row.iter().map(|cell| csv_cell(cell)).collect::<Vec<_>>().join(","))
        .collect::<Vec<_>>()
        .join("\n");
    let mut response = body.into_response();
    let headers = response.headers_mut();
    headers.insert("content-type", "text/csv; charset=utf-8".parse().expect("valid header"));
    headers.insert("cache-control", "private, no-store".parse().expect("valid header"));
    let filename = format!("recruvault-placements-{}.csv", placements::today());
    if let Ok(value) = format!("attachment; filename=\"{filename}\"").parse() {
        headers.insert("content-disposition", value);
    }
    Ok(response)
}
