use laravel::db;
use laravel::prelude::*;
use serde_json::json;

use crate::documents::{scan, storage};

/// A job queued this long ago and still waiting means workers aren't draining.
const STALE_JOB_SECONDS: i64 = 900;

async fn database_ready() -> bool {
    db::query!("SELECT 1").scalar::<i32>().await.is_ok()
}

/// Jobs run in queue workers, which can't report their own outage. The queue can: jobs stop
/// draining and age past the threshold, or failures pile up.
async fn jobs_state() -> &'static str {
    let cutoff = laravel::now().timestamp().as_second() - STALE_JOB_SECONDS;
    let stale = db::query!("SELECT count(*) FROM jobs WHERE available_at < {cutoff} AND reserved_at IS NULL")
        .scalar::<i64>()
        .await;
    match stale {
        Ok(Some(0)) | Ok(None) => "ok",
        Ok(Some(_)) => "backlog",
        Err(_) => "unavailable",
    }
}

/// Readiness. The database and object store are required; a scanner outage or job backlog is
/// degraded, since reads and the rest of the app keep working.
pub async fn show() -> Response {
    let (database, storage, scanner, jobs) =
        tokio::join!(database_ready(), storage::ready(), scan::ready(), jobs_state());
    let ready = database && storage;
    let status = match (ready, scanner && jobs == "ok") {
        (false, _) => "unavailable",
        (true, true) => "ok",
        (true, false) => "degraded",
    };
    let state = |up: bool| if up { "ok" } else { "unavailable" };

    let body = Json(json!({
        "status": status,
        "check": "readiness",
        "database": state(database),
        "storage": state(storage),
        "scanner": state(scanner),
        "jobs": jobs,
    }));
    let code = if ready {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };

    let mut response = (code, body).into_response();
    response
        .headers_mut()
        .insert("cache-control", "no-store".parse().expect("valid header"));
    response
}
