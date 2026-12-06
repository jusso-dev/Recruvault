//! Durable object deletion. Tasks are written in the same transaction as the database change that
//! orphans the object, then retried until they succeed or dead-letter. An object that's already
//! gone counts as deleted.

use laravel::db;
use laravel::str::Uuid;
use laravel::time::{SignedDuration, Timestamp};

use crate::documents::storage;

pub const MAX_ATTEMPTS: i32 = 8;
const LEASE: SignedDuration = SignedDuration::from_mins(5);
const STUCK_AFTER: SignedDuration = SignedDuration::from_hours(24);
const STUCK_ATTEMPTS: i32 = 3;

fn now() -> Timestamp {
    laravel::now().into()
}

pub async fn enqueue(storage_key: &str, owner_scope: Option<&str>, erasure_id: Option<Uuid>) -> laravel::Result<()> {
    let at = now();
    db::query!(
        "INSERT INTO deletion_tasks (storage_key, owner_scope, erasure_id, state, available_at)
         VALUES ({storage_key}, {owner_scope}, {erasure_id}, 'pending', {at})"
    )
    .insert()
    .await?;
    Ok(())
}

/// Claims due tasks with `SKIP LOCKED` and a lease, so concurrent workers never share one.
async fn claim(limit: i64, erasure_id: Option<Uuid>) -> laravel::Result<Vec<(Uuid, String, i32)>> {
    db::transaction(async |_| {
        let at = now();
        let rows = db::query!(
            "SELECT id, storage_key, attempts FROM deletion_tasks
             WHERE state = 'pending' AND available_at <= {at} AND ({erasure_id}::uuid IS NULL OR erasure_id = {erasure_id})
             ORDER BY created_at LIMIT {limit} FOR UPDATE SKIP LOCKED"
        )
        .select()
        .await?;
        let tasks: Vec<(Uuid, String, i32)> = rows
            .iter()
            .map(|row| Ok((row.try_get("id")?, row.try_get("storage_key")?, row.try_get("attempts")?)))
            .collect::<laravel::Result<_>>()?;

        let ids: Vec<Uuid> = tasks.iter().map(|(id, _, _)| *id).collect();
        if !ids.is_empty() {
            let until = at.checked_add(LEASE).unwrap_or(at);
            db::query!("UPDATE deletion_tasks SET available_at = {until} WHERE id IN ({...ids})").update().await?;
        }

        Ok(tasks)
    })
    .await
}

pub async fn process(limit: i64, erasure_id: Option<Uuid>) -> laravel::Result<u64> {
    let mut finished = 0;

    for (id, key, attempts) in claim(limit, erasure_id).await? {
        if let Err(error) = storage::delete(&key).await
            && !storage::is_missing(&error)
        {
            let attempts = attempts + 1;
            let dead = attempts >= MAX_ATTEMPTS;
            let state = if dead { "dead" } else { "pending" };
            let message: String = crate::observability::redact(&error.to_string())
                .chars()
                .take(240)
                .collect();
            let retry_at = now()
                .checked_add(SignedDuration::from_secs(2_i64.pow(attempts as u32).min(300)))
                .unwrap_or_else(|_| now());
            if dead {
                tracing::error!(task_id = %id, attempts, "object deletion dead-lettered");
            } else {
                tracing::warn!(task_id = %id, attempts, "object deletion will retry");
            }

            db::query!(
                "UPDATE deletion_tasks SET attempts = {attempts}, state = {state}, last_error = {message}, available_at = {retry_at} WHERE id = {id}"
            )
            .update()
            .await?;
            continue;
        }

        let at = now();
        db::query!("UPDATE deletion_tasks SET state = 'done', completed_at = {at}, last_error = NULL WHERE id = {id} AND state = 'pending'")
            .update()
            .await?;
        finished += 1;
    }

    if finished > 0 {
        complete_finished_erasures().await?;
    }
    Ok(finished)
}

/// Requeues dead tasks, all or the given IDs. Safe to repeat: deleting an absent object succeeds.
pub async fn retry_dead(ids: &[Uuid]) -> laravel::Result<u64> {
    let at = now();
    let ids = ids.to_vec();
    let count = if ids.is_empty() {
        db::query!("UPDATE deletion_tasks SET state = 'pending', attempts = 0, available_at = {at}, last_error = NULL WHERE state = 'dead'")
            .update()
            .await?
    } else {
        db::query!(
            "UPDATE deletion_tasks SET state = 'pending', attempts = 0, available_at = {at}, last_error = NULL WHERE state = 'dead' AND id IN ({...ids})"
        )
        .update()
        .await?
    };
    Ok(count)
}

#[derive(Debug, serde::Serialize)]
pub struct QueueStats {
    pub pending: i64,
    pub dead: i64,
    pub stuck: i64,
}

pub async fn stats() -> laravel::Result<QueueStats> {
    let stuck_before = now().checked_sub(STUCK_AFTER).unwrap_or_else(|_| now());
    let row = db::query!(
        "SELECT count(*) FILTER (WHERE state = 'pending') AS pending,
                count(*) FILTER (WHERE state = 'dead') AS dead,
                count(*) FILTER (WHERE state = 'pending' AND (attempts >= {STUCK_ATTEMPTS} OR created_at < {stuck_before})) AS stuck
         FROM deletion_tasks"
    )
    .select_one()
    .await?
    .expect("aggregate row");

    Ok(QueueStats {
        pending: row.try_get("pending")?,
        dead: row.try_get("dead")?,
        stuck: row.try_get("stuck")?,
    })
}

/// Marks purge and erasure records finished once every linked task is done.
pub async fn complete_finished_erasures() -> laravel::Result<u64> {
    let at = now();
    db::query!(
        "UPDATE erasure_records e SET cleanup_finished_at = {at}
         WHERE cleanup_pending_at IS NOT NULL AND cleanup_finished_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM deletion_tasks t WHERE t.erasure_id = e.id AND t.state <> 'done')"
    )
    .update()
    .await
}
