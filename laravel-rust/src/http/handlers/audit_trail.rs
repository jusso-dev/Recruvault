//! The organisation's audit trail, newest first, with its hash-chain check.

use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::json;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::audit;
use crate::http::shell;
use crate::models::User;

const PAGE_SIZE: i64 = 100;

#[laravel::query]
pub struct AuditQuery {
    pub before: Option<i32>,
    pub full: Option<String>,
}

pub async fn index(Authenticated(user): Authenticated<User>, Query(query): Query<AuditQuery>) -> laravel::Result<Page> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::AuditView)).await?;
    let (org, before, limit) = (ctx.org_id, query.before.unwrap_or(i32::MAX), PAGE_SIZE + 1);
    let full = query.full.as_deref() == Some("1");

    let mut events = db::query!(
        "SELECT id, seq, created_at, actor_type, action, target_type, target_id, ip FROM audit_events
         WHERE org_id = {org} AND seq < {before} ORDER BY seq DESC LIMIT {limit}"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(json!({
            "id": r.try_get::<Uuid>("id")?, "seq": r.try_get::<i32>("seq")?,
            "createdAt": r.try_get::<Timestamp>("created_at")?, "actorType": r.try_get::<String>("actor_type")?,
            "action": r.try_get::<String>("action")?, "targetType": r.try_get::<String>("target_type")?,
            "targetId": r.try_get::<Option<String>>("target_id")?, "ip": r.try_get::<Option<String>>("ip")?,
        }))
    })
    .collect::<laravel::Result<Vec<_>>>()?;
    let has_more = events.len() as i64 > PAGE_SIZE;
    events.truncate(PAGE_SIZE as usize);

    let integrity = if full {
        audit::verify_chain(Some(org)).await?
    } else {
        audit::verify_chain_incremental(Some(org)).await?
    };

    Ok(inertia::render(
        "dashboard/Audit",
        props! {
            shell => shell::org(&ctx),
            events => events,
            hasMore => has_more,
            paged => query.before.is_some(),
            full => full,
            integrity => json!({ "ok": integrity.ok, "brokenAtSeq": integrity.broken_at_seq }),
        },
    ))
}
