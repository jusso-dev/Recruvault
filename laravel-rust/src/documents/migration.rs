//! Legacy plaintext objects to document envelopes. Each document is sealed to its owner's vault
//! public key, so no customer key has to be unlocked. Per document:
//!
//! 1. Claim a lease on its `document_migrations` row, discarding an expired earlier attempt
//!    (key shredded, object queued for deletion).
//! 2. Read the original and check it against the stored checksum and size.
//! 3. Write ciphertext under a new opaque key, read it back, decrypt, and compare.
//! 4. In one transaction: switch the row to the new object, mark the migration done, and queue
//!    the original for durable deletion.
//!
//! The original stays referenced and readable until step 4 commits, so a crash at any point
//! never loses the only usable copy.

use laravel::db;
use laravel::str::Uuid;
use laravel::time::{SignedDuration, Timestamp};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::crypto::keys::{self, WrapSpec};
use crate::crypto::vault;
use crate::documents::deletion;
use crate::documents::envelope::{self, ENVELOPE_VERSION, aad};
use crate::documents::storage::{self, Scope};

const MAX_ATTEMPTS: i32 = 5;
pub const DEFAULT_LEASE: SignedDuration = SignedDuration::from_mins(10);
const RENDER_DELEGATED: [&str; 2] = ["jd", "nda"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Table {
    Documents,
    WalletDocuments,
}

impl Table {
    fn name(self) -> &'static str {
        match self {
            Self::Documents => "documents",
            Self::WalletDocuments => "wallet_documents",
        }
    }
}

struct LegacyRow {
    table: Table,
    id: Uuid,
    owner_type: &'static str,
    owner_id: Uuid,
    kind: String,
    storage_key: String,
    checksum: Option<String>,
    size_bytes: Option<i32>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub legacy_before: i64,
    pub migrated: i64,
    pub awaiting_enrollment: i64,
    pub busy: i64,
    pub failed: i64,
    pub remaining: i64,
}

fn now() -> Timestamp {
    laravel::now().into()
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Legacy plaintext rows still to migrate. Pending and scanning files are left to the scanner,
/// and failed migrations are excluded (they show in the totals).
pub async fn count_legacy() -> laravel::Result<i64> {
    let count: Option<i64> = db::query!(
        "SELECT (SELECT count(*) FROM documents d WHERE d.envelope_version = 0 AND d.dek_id IS NULL AND d.org_id IS NOT NULL
                   AND d.scan_status IN ('clean', 'infected', 'error')
                   AND NOT EXISTS (SELECT 1 FROM document_migrations m WHERE m.table_name = 'documents' AND m.document_id = d.id AND m.state = 'failed'))
              + (SELECT count(*) FROM wallet_documents w WHERE w.envelope_version = 0 AND w.dek_id IS NULL
                   AND w.scan_status IN ('clean', 'infected', 'error')
                   AND NOT EXISTS (SELECT 1 FROM document_migrations m WHERE m.table_name = 'wallet_documents' AND m.document_id = w.id AND m.state = 'failed'))"
    )
    .scalar()
    .await?;
    Ok(count.unwrap_or(0))
}

async fn legacy_rows(limit: i64) -> laravel::Result<Vec<LegacyRow>> {
    let mut rows: Vec<LegacyRow> = db::query!(
        "SELECT d.id, d.org_id, d.kind, d.storage_key, d.checksum, d.size_bytes FROM documents d
         WHERE d.envelope_version = 0 AND d.dek_id IS NULL AND d.org_id IS NOT NULL AND d.scan_status IN ('clean', 'infected', 'error')
           AND NOT EXISTS (SELECT 1 FROM document_migrations m WHERE m.table_name = 'documents' AND m.document_id = d.id AND m.state = 'failed')
         ORDER BY d.created_at LIMIT {limit}"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(LegacyRow {
            table: Table::Documents,
            id: r.try_get("id")?,
            owner_type: "organisation",
            owner_id: r.try_get("org_id")?,
            kind: r.try_get("kind")?,
            storage_key: r.try_get("storage_key")?,
            checksum: r.try_get("checksum")?,
            size_bytes: r.try_get("size_bytes")?,
        })
    })
    .collect::<laravel::Result<_>>()?;

    let rest = (limit - rows.len() as i64).max(0);
    let wallet = db::query!(
        "SELECT w.id, w.candidate_account_id, w.kind, w.storage_key, w.checksum FROM wallet_documents w
         WHERE w.envelope_version = 0 AND w.dek_id IS NULL AND w.scan_status IN ('clean', 'infected', 'error')
           AND NOT EXISTS (SELECT 1 FROM document_migrations m WHERE m.table_name = 'wallet_documents' AND m.document_id = w.id AND m.state = 'failed')
         ORDER BY w.created_at LIMIT {rest}"
    )
    .select()
    .await?;
    for r in &wallet {
        rows.push(LegacyRow {
            table: Table::WalletDocuments,
            id: r.try_get("id")?,
            owner_type: "candidate",
            owner_id: r.try_get("candidate_account_id")?,
            kind: r.try_get("kind")?,
            storage_key: r.try_get("storage_key")?,
            checksum: r.try_get("checksum")?,
            size_bytes: None,
        });
    }
    Ok(rows)
}

/// Takes the per-document lease. `None` when another worker holds it.
async fn claim(row: &LegacyRow, lease: SignedDuration) -> laravel::Result<Option<Uuid>> {
    let (table, id, old_key, owner) = (row.table.name(), row.id, &row.storage_key, row.owner_id.to_string());
    let epoch = Timestamp::UNIX_EPOCH;
    db::transaction(async |_| {
        db::query!(
            "INSERT INTO document_migrations (table_name, document_id, old_storage_key, new_storage_key, state, attempts, updated_at)
             VALUES ({table}, {id}, {old_key}, '', 'uploading', 0, {epoch}) ON CONFLICT (table_name, document_id) DO NOTHING"
        )
        .insert()
        .await?;
        let Some(m) = db::query!(
            "SELECT id, state, updated_at, dek_id, new_storage_key, attempts FROM document_migrations
             WHERE table_name = {table} AND document_id = {id} FOR UPDATE"
        )
        .select_one()
        .await?
        else {
            return Ok(None);
        };
        let state: String = m.try_get("state")?;
        let updated: Timestamp = m.try_get("updated_at")?;
        if state != "uploading" || updated > now().checked_sub(lease).unwrap_or(epoch) {
            return Ok(None);
        }

        // Discard the earlier attempt that stopped before switching...
        if let Some(dek_id) = m.try_get::<Option<Uuid>>("dek_id")? {
            keys::shred_data_key(dek_id).await?;
        }
        let stale: String = m.try_get("new_storage_key")?;
        if !stale.is_empty() {
            deletion::enqueue(&stale, Some(&owner), None).await?;
        }
        let (migration_id, attempts, at): (Uuid, i32, Timestamp) = (m.try_get("id")?, m.try_get("attempts")?, now());
        let next = attempts + 1;
        db::query!(
            "UPDATE document_migrations SET old_storage_key = {old_key}, new_storage_key = '', dek_id = NULL,
               attempts = {next}, updated_at = {at} WHERE id = {migration_id}"
        )
        .update()
        .await?;
        Ok(Some(migration_id))
    })
    .await
}

async fn migrate_one(row: &LegacyRow, public_key: &str, key_version: i32, migration_id: Uuid) -> laravel::Result<()> {
    let original = storage::get(&row.storage_key).await?;
    let checksum = digest(&original);
    if row.checksum.as_deref().is_some_and(|c| c != checksum) {
        return Err(laravel::Error::msg("Original checksum does not match."));
    }
    if row.size_bytes.is_some_and(|size| size as usize != original.len()) {
        return Err(laravel::Error::msg("Original size does not match."));
    }

    let (dek_id, dek) = keys::create_data_key(&WrapSpec::Sealed {
        recipient_public_key: public_key.into(),
        owner_type: row.owner_type.into(),
        owner_id: row.owner_id,
        purpose: row.kind.clone(),
        key_version,
    })
    .await?;
    if row.table == Table::Documents && RENDER_DELEGATED.contains(&row.kind.as_str()) {
        let render = keys::wrap_legacy_dek(&dek)?;
        db::query!("UPDATE data_keys SET render_wrapped = {render} WHERE id = {dek_id}")
            .update()
            .await?;
    }
    let scope = if row.table == Table::Documents {
        Scope::Org
    } else {
        Scope::Wallet
    };
    let new_key = storage::opaque_key(scope, row.owner_id);
    db::query!(
        "UPDATE document_migrations SET dek_id = {dek_id}, new_storage_key = {new_key} WHERE id = {migration_id}"
    )
    .update()
    .await?;

    let aad = aad(row.owner_type, row.owner_id, row.id, &row.kind, ENVELOPE_VERSION);
    let ciphertext = vault::encrypt_document_bytes(&dek, &original, &aad).map_err(|e| laravel::Error::msg(e.0))?;
    envelope::put(&new_key, ciphertext).await?;
    let round_trip = vault::decrypt_document_bytes(&dek, &storage::get(&new_key).await?, &aad)
        .map_err(|_| laravel::Error::msg("Encrypted copy failed verification."))?;
    if round_trip.len() != original.len() || digest(&round_trip) != checksum {
        return Err(laravel::Error::msg("Encrypted copy failed verification."));
    }

    let (id, old_key, size, at) = (row.id, &row.storage_key, original.len() as i32, now());
    let owner = row.owner_id.to_string();
    db::transaction(async |_| {
        let owned = db::query!(
            "UPDATE document_migrations SET state = 'done', last_error = NULL, updated_at = {at}
             WHERE id = {migration_id} AND state = 'uploading' AND dek_id = {dek_id}"
        )
        .update()
        .await?;
        if owned == 0 {
            return Err(laravel::Error::msg("Migration lease was lost."));
        }
        let switched = match row.table {
            Table::Documents => db::query!(
                "UPDATE documents SET storage_key = {new_key}, dek_id = {dek_id}, envelope_version = {ENVELOPE_VERSION},
                   original_content_type = coalesce(original_content_type, content_type), content_type = 'application/octet-stream',
                   checksum = {checksum}, size_bytes = {size}
                 WHERE id = {id} AND storage_key = {old_key} AND envelope_version = 0"
            )
            .update()
            .await?,
            Table::WalletDocuments => db::query!(
                "UPDATE wallet_documents SET storage_key = {new_key}, dek_id = {dek_id}, envelope_version = {ENVELOPE_VERSION},
                   original_content_type = coalesce(original_content_type, content_type), content_type = 'application/octet-stream',
                   checksum = {checksum}
                 WHERE id = {id} AND storage_key = {old_key} AND envelope_version = 0"
            )
            .update()
            .await?,
        };
        if switched == 0 {
            return Err(laravel::Error::msg("Document changed during migration."));
        }
        deletion::enqueue(old_key, Some(&owner), None).await
    })
    .await
}

/// Records a failed attempt. After the last attempt, gives up on the document: the original
/// stays in place and readable. Returns whether it gave up.
async fn record_failure(migration_id: Uuid, row: &LegacyRow, error: &laravel::Error) -> laravel::Result<bool> {
    let message: String = error.to_string().chars().take(200).collect();
    let owner = row.owner_id.to_string();
    db::transaction(async |_| {
        let Some(m) = db::query!("SELECT state, attempts, dek_id, new_storage_key FROM document_migrations WHERE id = {migration_id} FOR UPDATE")
            .select_one()
            .await?
        else {
            return Ok(false);
        };
        if m.try_get::<String>("state")? != "uploading" {
            return Ok(false);
        }
        let exhausted = m.try_get::<i32>("attempts")? >= MAX_ATTEMPTS;
        if exhausted {
            if let Some(dek_id) = m.try_get::<Option<Uuid>>("dek_id")? {
                keys::shred_data_key(dek_id).await?;
            }
            let stale: String = m.try_get("new_storage_key")?;
            if !stale.is_empty() {
                deletion::enqueue(&stale, Some(&owner), None).await?;
            }
            db::query!(
                "UPDATE document_migrations SET state = 'failed', last_error = {message}, dek_id = NULL, new_storage_key = ''
                 WHERE id = {migration_id}"
            )
            .update()
            .await?;
        } else {
            db::query!("UPDATE document_migrations SET last_error = {message} WHERE id = {migration_id}")
                .update()
                .await?;
        }
        Ok(exhausted)
    })
    .await
}

/// Migrates one batch. Safe to run concurrently and to rerun after a crash. Counts only.
pub async fn run(batch_size: i64, lease: SignedDuration) -> laravel::Result<Report> {
    let mut report = Report {
        legacy_before: count_legacy().await?,
        ..Report::default()
    };

    for row in legacy_rows(batch_size).await? {
        let vault = keys::active_vault(row.owner_type, row.owner_id)
            .await?
            .filter(|v| v.private_key_wrapped.is_some());
        let Some(vault) = vault else {
            report.awaiting_enrollment += 1;
            continue;
        };
        let Some(migration_id) = claim(&row, lease).await? else {
            report.busy += 1;
            continue;
        };
        match migrate_one(&row, &vault.public_key, vault.version, migration_id).await {
            Ok(()) => report.migrated += 1,
            Err(error) => {
                if record_failure(migration_id, &row, &error).await? {
                    report.failed += 1;
                }
                tracing::warn!(table = row.table.name(), document_id = %row.id, "document migration attempt failed");
            }
        }
    }

    report.remaining = count_legacy().await?;
    tracing::info!(?report, "legacy document migration batch");
    Ok(report)
}
