//! Structured submission export as CSV or JSON: a controlled, audited action gated by role.

use std::collections::HashMap;

use laravel::db;
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::{Map, Value, json};

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::crypto::keys::{self, KeyMaterial};
use crate::domain::responses::fields_for;
use crate::http::RequestMeta;
use crate::models::{ActorType, FieldType, JobRequest, User};

#[laravel::query]
pub struct ExportQuery {
    pub format: Option<String>,
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

/// Quotes every cell and neutralises spreadsheet formulas in answers a candidate controls.
pub fn csv_cell(value: &str) -> String {
    let guarded = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    format!("\"{}\"", guarded.replace('"', "\"\""))
}

pub async fn show(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Query(query): Query<ExportQuery>,
) -> laravel::Result<Response> {
    let ctx = match guards::require_org(Some(&user), Some(Permission::ExportData)).await {
        Ok(ctx) => ctx,
        Err(e) => return Ok(error(StatusCode::FORBIDDEN, e.to_string())),
    };
    // A locked vault is a state the user can fix, not a server error...
    let vault = match guards::require_unlocked_org(Some(&user), Some(Permission::ExportData)).await {
        Ok((_, vault)) => vault,
        Err(e) => return Ok(error(StatusCode::CONFLICT, e.to_string())),
    };
    let json_format = query.format.as_deref() == Some("json");

    let Some(role) = JobRequest::find(id).await?.filter(|r| r.org_id == ctx.org_id) else {
        return Ok(error(StatusCode::NOT_FOUND, "Not found"));
    };
    if !ctx.can(Permission::SubmissionsViewAll) && role.created_by != ctx.user_id {
        return Ok(error(StatusCode::FORBIDDEN, "You can only export your own requests."));
    }

    let fields: Vec<_> = fields_for(id)
        .await?
        .into_iter()
        .filter(|f| !matches!(f.kind, FieldType::FileUpload))
        .collect();
    // Drafts are wrapped for the responder's link only and aren't applications yet...
    let submissions = db::query!(
        "SELECT id, status, submitted_at, responder_email FROM submissions
         WHERE request_id = {id} AND purged_at IS NULL AND status <> 'started' ORDER BY submitted_at"
    )
    .select()
    .await?;
    let ids: Vec<Uuid> = submissions.iter().filter_map(|r| r.try_get("id").ok()).collect();
    let values = if ids.is_empty() {
        Vec::new()
    } else {
        db::query!("SELECT submission_id, field_id, value_encrypted, dek_id FROM submission_values WHERE submission_id IN ({...ids})").select().await?
    };

    let material = KeyMaterial::crk(vault.crk);
    let mut cache: HashMap<Uuid, Vec<u8>> = HashMap::new();
    let mut rows: Vec<Map<String, Value>> = Vec::new();

    for submission in &submissions {
        let submission_id: Uuid = submission.try_get("id")?;
        let mut row = Map::new();
        row.insert("submission_id".into(), json!(submission_id));
        row.insert("status".into(), json!(submission.try_get::<String>("status")?));
        let submitted: Option<laravel::time::Timestamp> = submission.try_get("submitted_at")?;
        row.insert(
            "submitted_at".into(),
            json!(submitted.map(|t| t.to_string()).unwrap_or_default()),
        );
        row.insert(
            "responder_email".into(),
            json!(
                submission
                    .try_get::<Option<String>>("responder_email")?
                    .unwrap_or_default()
            ),
        );

        for field in &fields {
            let stored = values.iter().find(|v| {
                v.try_get::<Uuid>("submission_id").ok() == Some(submission_id)
                    && v.try_get::<Uuid>("field_id").ok() == Some(field.id)
            });
            let value = match stored {
                Some(v) => {
                    let dek_id: Uuid = v.try_get("dek_id")?;
                    if let std::collections::hash_map::Entry::Vacant(e) = cache.entry(dek_id) {
                        e.insert(keys::data_key(dek_id, &material).await?);
                    }
                    keys::decrypt_field_with_key(&v.try_get::<String>("value_encrypted")?, &cache[&dek_id])?
                }
                None => String::new(),
            };
            row.insert(field.label.clone(), json!(value));
        }
        rows.push(row);
    }

    let format = if json_format { "json" } else { "csv" };
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            &format!("export.data.{format}"),
            "request",
            Some(&id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await?;

    let (body, content_type) = if json_format {
        (serde_json::to_vec(&rows)?, "application/json")
    } else {
        let headers: Vec<String> = rows
            .first()
            .map(|r| r.keys().cloned().collect())
            .unwrap_or_else(|| vec!["submission_id".into()]);
        let mut lines = vec![headers.iter().map(|h| csv_cell(h)).collect::<Vec<_>>().join(",")];
        for row in &rows {
            lines.push(
                headers
                    .iter()
                    .map(|h| csv_cell(row.get(h).and_then(Value::as_str).unwrap_or_default()))
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        (lines.join("\n").into_bytes(), "text/csv; charset=utf-8")
    };

    let mut response = body.into_response();
    let headers = response.headers_mut();
    headers.insert("content-type", content_type.parse().expect("valid header"));
    headers.insert("cache-control", "private, no-store".parse().expect("valid header"));
    if let Ok(value) = format!("attachment; filename=\"recruvault-export-{id}.{format}\"").parse() {
        headers.insert("content-disposition", value);
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::csv_cell;

    #[test]
    fn neutralises_formulas_and_quotes() {
        assert_eq!(csv_cell("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
        assert_eq!(csv_cell("-1"), "\"'-1\"");
        assert_eq!(csv_cell("plain"), "\"plain\"");
    }
}
