//! Matched-role alerts: the organisation's automation settings and recent activity.

use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::json;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::job_alerts;
use crate::http::shell;
use crate::models::User;

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    let org = ctx.org_id;
    let settings = db::query!("SELECT enabled, minimum_match_score FROM recruiter_match_settings WHERE org_id = {org}")
        .select_one()
        .await?;
    let activity = db::query!(
        "SELECT r.id, r.title, count(n.id)::int AS notifications,
                count(n.id) FILTER (WHERE n.status = 'sent')::int AS sent, max(n.updated_at) AS last_activity_at
         FROM job_match_notifications n JOIN requests r ON r.id = n.request_id
         WHERE n.org_id = {org} GROUP BY r.id ORDER BY max(n.updated_at) DESC LIMIT 8"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(json!({
            "roleId": r.try_get::<Uuid>("id")?, "title": r.try_get::<String>("title")?,
            "notifications": r.try_get::<i32>("notifications")?, "sent": r.try_get::<i32>("sent")?,
            "lastActivityAt": r.try_get::<Option<Timestamp>>("last_activity_at")?,
        }))
    })
    .collect::<laravel::Result<Vec<_>>>()?;

    Ok(inertia::render(
        "dashboard/JobAlerts",
        props! {
            shell => shell::org(&ctx),
            settings => json!({
                "enabled": settings.as_ref().and_then(|r| r.try_get::<bool>("enabled").ok()).unwrap_or(false),
                "minimumMatchScore": settings.as_ref().and_then(|r| r.try_get::<i32>("minimum_match_score").ok()).unwrap_or(50),
            }),
            activity => activity,
        },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateSettings {
    pub enabled: Option<String>,
    #[validate(required, min_value(1), max_value(100))]
    pub minimum_match_score: i32,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<UpdateSettings>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    job_alerts::update_recruiter_settings(&ctx, form.enabled.is_some(), form.minimum_match_score).await?;
    inertia::flash("toast", "Matched role alert settings saved.")?;
    Ok(Redirect::back())
}
