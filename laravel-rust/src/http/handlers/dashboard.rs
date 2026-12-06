//! The organisation dashboard: roles, pipeline counts, and applications shared for review.

use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::json;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::http::shell;
use crate::models::User;

const DAY_MS: i64 = 86_400_000;

/// Six Monday-start weeks of candidate arrivals, oldest first.
fn week_series(created: &[i64], now: Timestamp) -> Vec<serde_json::Value> {
    let weekday: i64 = now.strftime("%u").to_string().parse().unwrap_or(1);
    let today = now.as_millisecond().div_euclid(DAY_MS) * DAY_MS;
    let monday = today - (weekday - 1) * DAY_MS;
    (0..6)
        .map(|index| {
            let start = monday - (5 - index) * 7 * DAY_MS;
            let end = start + 7 * DAY_MS;
            json!({
                "start": Timestamp::from_millisecond(start).ok(),
                "value": created.iter().filter(|at| (start..end).contains(*at)).count(),
            })
        })
        .collect()
}

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), None).await?;
    let (org, me, all) = (ctx.org_id, &ctx.user_id, ctx.can(Permission::SubmissionsViewAll));

    let roles = db::query!(
        "SELECT r.id, r.title, r.status, r.listed, r.expires_at,
                count(s.id)::int AS candidates,
                count(s.id) FILTER (WHERE s.status = 'received')::int AS received
         FROM requests r LEFT JOIN submissions s ON s.request_id = r.id
         WHERE r.org_id = {org} AND ({all} OR r.created_by = {me})
         GROUP BY r.id ORDER BY r.created_at DESC"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(json!({
            "id": r.try_get::<Uuid>("id")?,
            "title": r.try_get::<String>("title")?,
            "status": r.try_get::<String>("status")?,
            "listed": r.try_get::<bool>("listed")?,
            "expiresAt": r.try_get::<Option<Timestamp>>("expires_at")?,
            "candidates": r.try_get::<i32>("candidates")?,
            "received": r.try_get::<i32>("received")?,
        }))
    })
    .collect::<laravel::Result<Vec<_>>>()?;

    let pipeline = db::query!(
        "SELECT s.status, s.created_at FROM submissions s JOIN requests r ON r.id = s.request_id
         WHERE r.org_id = {org} AND ({all} OR r.created_by = {me})"
    )
    .select()
    .await?;
    let statuses: Vec<String> = pipeline.iter().filter_map(|r| r.try_get("status").ok()).collect();
    let created: Vec<i64> = pipeline
        .iter()
        .filter_map(|r| r.try_get::<Timestamp>("created_at").ok())
        .map(|t| t.as_millisecond())
        .collect();
    let count = |set: &[&str]| statuses.iter().filter(|s| set.contains(&s.as_str())).count();

    let shared = db::query!(
        "SELECT s.id AS submission_id, r.id AS request_id, r.title, s.status, s.purged_at, sh.created_at AS shared_at
         FROM submission_shares sh JOIN submissions s ON s.id = sh.submission_id JOIN requests r ON r.id = s.request_id
         WHERE sh.user_id = {me} AND r.org_id = {org} ORDER BY sh.created_at DESC"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(json!({
            "submissionId": r.try_get::<Uuid>("submission_id")?,
            "requestId": r.try_get::<Uuid>("request_id")?,
            "requestTitle": r.try_get::<String>("title")?,
            "status": r.try_get::<String>("status")?,
            "purged": r.try_get::<Option<Timestamp>>("purged_at")?.is_some(),
            "sharedAt": r.try_get::<Timestamp>("shared_at")?,
        }))
    })
    .collect::<laravel::Result<Vec<_>>>()?;

    let now: Timestamp = laravel::now().into();
    let fortnight = now.as_millisecond() + 14 * DAY_MS;
    let closing_soon = roles
        .iter()
        .filter(|r| matches!(r["status"].as_str(), Some("open" | "closing_soon")))
        .filter_map(|r| r["expiresAt"].as_str()?.parse::<Timestamp>().ok())
        .filter(|at| (now.as_millisecond()..=fortnight).contains(&at.as_millisecond()))
        .count();

    let active_roles = roles
        .iter()
        .filter(|r| matches!(r["status"].as_str(), Some("open" | "closing_soon")))
        .count();
    let show_shared = !shared.is_empty() || !ctx.can(Permission::RequestsCreate);
    let open_rfqs = if ctx.can(Permission::RequestsCreate) {
        crate::domain::rfq::open_rfqs(&ctx).await?
    } else {
        Vec::new()
    };

    let courtesy = if ctx.can(Permission::RequestsCreate) {
        Some(crate::domain::courtesy::overview(&ctx).await?)
    } else {
        None
    };

    Ok(inertia::render(
        "dashboard/Index",
        props! {
            shell => shell::org(&ctx),
            today => now,
            orgName => ctx.org_name.clone(),
            canCreate => ctx.can(Permission::RequestsCreate),
            canAudit => ctx.can(Permission::AuditView),
            placementAlerts => crate::domain::placements::alerts(&ctx).await?,
            showShared => show_shared,
            roles => roles,
            shared => shared,
            courtesy => courtesy,
            activity => week_series(&created, now),
            openRfqs => open_rfqs,
            metrics => json!({
                "activeRoles": active_roles,
                "candidates": statuses.len(),
                "awaitingAction": count(&["received", "follow_up"]),
                "placements": count(&["placed"]),
                "closingSoon": closing_soon,
            }),
            distribution => json!([
                { "label": "Review", "value": count(&["received", "under_review", "follow_up"]), "tone": "review" },
                { "label": "Shortlisted", "value": count(&["shortlisted"]), "tone": "shortlisted" },
                { "label": "Interview", "value": count(&["interview"]), "tone": "interview" },
                { "label": "Offer", "value": count(&["offer", "accepted"]), "tone": "offer" },
                { "label": "Placed", "value": count(&["placed"]), "tone": "placed" },
            ]),
        },
    ))
}
