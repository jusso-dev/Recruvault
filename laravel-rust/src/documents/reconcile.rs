//! Compares the object store with the database. An object no row, in-flight migration, or open
//! deletion task references is an orphan (an upload whose row never committed) and, once old
//! enough, is queued for deletion. Document and draft keys created before their row committed
//! are shredded the same way. The report holds counts only.

use laravel::db;
use laravel::str::Uuid;
use laravel::time::{SignedDuration, Timestamp};
use serde::Serialize;

use crate::crypto::keys;
use crate::documents::{deletion, storage};

const ORPHAN_MIN_AGE: SignedDuration = SignedDuration::from_hours(24);
const DONE_TASK_RETENTION: SignedDuration = SignedDuration::from_hours(90 * 24);
const ORPHAN_KEY_BATCH: i64 = 500;
/// Only purposes whose keys are written ahead of their row. Submission, wallet-item, and
/// rotation keys are never considered.
const ORPHANABLE_PURPOSES: [&str; 6] = ["jd", "nda", "evidence", "resume", "cover_letter", "draft"];

fn now() -> Timestamp {
    laravel::now().into()
}

pub async fn shred_orphan_keys() -> laravel::Result<usize> {
    let before = now().checked_sub(ORPHAN_MIN_AGE).unwrap_or_else(|_| now());
    let purposes = ORPHANABLE_PURPOSES.to_vec();
    let orphans: Vec<Uuid> = db::query!(
        "SELECT k.id FROM data_keys k WHERE k.shredded_at IS NULL AND k.purpose IN ({...purposes}) AND k.created_at < {before}
           AND NOT EXISTS (SELECT 1 FROM documents WHERE dek_id = k.id)
           AND NOT EXISTS (SELECT 1 FROM wallet_documents WHERE dek_id = k.id)
           AND NOT EXISTS (SELECT 1 FROM document_migrations WHERE dek_id = k.id)
           AND NOT EXISTS (SELECT 1 FROM submission_values WHERE dek_id = k.id)
           AND NOT EXISTS (SELECT 1 FROM wallet_items WHERE dek_id = k.id)
         LIMIT {ORPHAN_KEY_BATCH}"
    )
    .select()
    .await?
    .iter()
    .map(|r| r.try_get("id"))
    .collect::<laravel::Result<_>>()?;

    if !orphans.is_empty() {
        db::transaction(async |_| {
            for id in &orphans {
                keys::shred_data_key(*id).await?;
            }
            Ok(())
        })
        .await?;
    }
    Ok(orphans.len())
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub objects: usize,
    pub orphans_queued: usize,
    pub orphan_keys_shredded: usize,
    pub pending_tasks: i64,
    pub dead_tasks: i64,
    pub stuck_tasks: i64,
    pub stuck_migrations: i64,
    pub erasures_finished: u64,
    pub done_tasks_pruned: u64,
}

pub async fn run() -> laravel::Result<Report> {
    let mut objects = storage::list(Some("org/")).await?;
    objects.extend(storage::list(Some("wallet/")).await?);

    let referenced: std::collections::HashSet<String> = db::query!(
        "SELECT storage_key AS key FROM documents
         UNION SELECT storage_key FROM wallet_documents
         UNION SELECT old_storage_key FROM document_migrations WHERE state = 'uploading'
         UNION SELECT new_storage_key FROM document_migrations WHERE state = 'uploading' AND new_storage_key IS NOT NULL
         UNION SELECT storage_key FROM deletion_tasks WHERE state <> 'done'"
    )
    .select()
    .await?
    .iter()
    .filter_map(|r| r.try_get::<String>("key").ok())
    .collect();

    // Uploads write the object before the row commits, so young objects are left alone...
    let cutoff = now().checked_sub(ORPHAN_MIN_AGE).unwrap_or_else(|_| now()).as_second();
    let orphans: Vec<&String> = objects
        .iter()
        .filter(|(key, modified)| !referenced.contains(key) && modified.is_none_or(|at| at <= cutoff))
        .map(|(key, _)| key)
        .collect();

    if !orphans.is_empty() {
        db::transaction(async |_| {
            for key in &orphans {
                deletion::enqueue(key, key.split('/').nth(1), None).await?;
            }
            Ok(())
        })
        .await?;
    }

    let pruned_before = now().checked_sub(DONE_TASK_RETENTION).unwrap_or_else(|_| now());
    let done_tasks_pruned =
        db::query!("DELETE FROM deletion_tasks WHERE state = 'done' AND completed_at < {pruned_before}")
            .delete()
            .await?;
    let stuck_before = now().checked_sub(ORPHAN_MIN_AGE).unwrap_or_else(|_| now());
    let stuck_migrations = db::query!(
        "SELECT count(*) FROM document_migrations WHERE state = 'uploading' AND updated_at < {stuck_before}"
    )
    .scalar::<i64>()
    .await?
    .unwrap_or(0);

    let queue = deletion::stats().await?;
    let report = Report {
        objects: objects.len(),
        orphans_queued: orphans.len(),
        orphan_keys_shredded: shred_orphan_keys().await?,
        pending_tasks: queue.pending,
        dead_tasks: queue.dead,
        stuck_tasks: queue.stuck,
        stuck_migrations,
        erasures_finished: deletion::complete_finished_erasures().await?,
        done_tasks_pruned,
    };

    if report.dead_tasks > 0 || report.stuck_tasks > 0 || report.stuck_migrations > 0 {
        tracing::error!(?report, "storage cleanup needs attention");
    } else {
        tracing::info!(?report, "storage reconciled");
    }
    Ok(report)
}
