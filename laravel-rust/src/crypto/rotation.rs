//! Customer key rotation. Every customer data key is rewrapped from the active vault version to
//! a new one in committed batches, so an interrupted run resumes. While a rotation is pending,
//! the new key is reachable from the active key through a bridge wrap so other sessions keep
//! reading rewrapped records. The active pointer flips only after a locked re-count finds none
//! left. Cancellation uses only the active key: the bridge recovers the pending key and every
//! moved record is rewrapped back.

use laravel::db;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::crypto::keys::{self, NewVault, ROTATION_BRIDGE_PURPOSE, bridge_aad, lock_vault_owner, open_owner_wrap};
use crate::crypto::vault::{self, KdfParams, field_aad, verifier_matches};
use crate::models::{DataKey, VaultKey};

const BATCH: i64 = 50;

#[derive(Clone, Copy, Debug)]
pub struct VaultOwner<'a> {
    pub owner_type: &'a str,
    pub owner_id: Uuid,
}

pub struct RotationInput<'a> {
    pub old_crk: &'a [u8],
    pub new_crk: &'a [u8],
    pub kdf: Option<&'a str>,
    pub kdf_salt: Option<&'a str>,
    pub kdf_params: Option<KdfParams>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RotationResult {
    pub from_version: i32,
    pub to_version: i32,
    pub rotated: u64,
    pub completed: bool,
    pub revoked_api_keys: u64,
}

fn rotation_error(message: &str) -> laravel::Error {
    laravel::abort_with(422, message)
}

async fn vault_rows(owner: VaultOwner<'_>) -> laravel::Result<(Option<VaultKey>, Option<VaultKey>)> {
    let rows = VaultKey::query()
        .filter(VaultKey::owner_type.eq(owner.owner_type) & VaultKey::owner_id.eq(owner.owner_id))
        .get()
        .await?;
    let find = |status: &str| rows.iter().find(|row| row.status == status).cloned();

    Ok((find("active"), find("pending")))
}

/// Customer-wrapped data keys still on `version`, locked for update. The bridge isn't a record.
async fn owned_at_version(owner: VaultOwner<'_>, version: i32, limit: i64) -> laravel::Result<Vec<DataKey>> {
    let (owner_type, owner_id) = (owner.owner_type, owner.owner_id);
    let ids: Vec<Uuid> = db::query!(
        "SELECT id FROM data_keys WHERE owner_type = {owner_type} AND owner_id = {owner_id} AND key_version = {version}
           AND key_source = 'customer' AND wrap_mode IN ('crk', 'sealed') AND shredded_at IS NULL
           AND purpose IS DISTINCT FROM {ROTATION_BRIDGE_PURPOSE}
         LIMIT {limit} FOR UPDATE"
    )
    .select()
    .await?
    .iter()
    .map(|row| row.try_get("id"))
    .collect::<laravel::Result<_>>()?;

    if ids.is_empty() {
        return Ok(Vec::new());
    }
    DataKey::query().filter(DataKey::id.is_in(ids)).get().await
}

async fn count_at_version(owner: VaultOwner<'_>, version: i32) -> laravel::Result<i64> {
    let (owner_type, owner_id) = (owner.owner_type, owner.owner_id);
    Ok(db::query!(
        "SELECT count(*) FROM data_keys WHERE owner_type = {owner_type} AND owner_id = {owner_id} AND key_version = {version}
           AND key_source = 'customer' AND wrap_mode IN ('crk', 'sealed') AND shredded_at IS NULL
           AND purpose IS DISTINCT FROM {ROTATION_BRIDGE_PURPOSE}"
    )
    .scalar::<i64>()
    .await?
    .unwrap_or(0))
}

fn private_key(vault_key: &VaultKey, crk: &[u8]) -> laravel::Result<String> {
    let wrapped = vault_key
        .private_key_wrapped
        .as_deref()
        .ok_or_else(|| laravel::Error::msg("Vault is locked."))?;
    let aad = vault::private_key_aad(
        &vault_key.owner_type,
        &vault_key.owner_id.to_string(),
        vault_key.version,
    );
    let raw = vault::open_crk_wrap(crk, wrapped, &aad).map_err(|e| laravel::Error::msg(e.0))?;

    String::from_utf8(raw).map_err(|_| laravel::Error::msg("Vault is locked."))
}

/// Rewraps one data key and proves the new envelope opens to the same key before it's written.
fn rewrap(
    owner: VaultOwner<'_>,
    row: &DataKey,
    from: (&VaultKey, &[u8]),
    to: (&VaultKey, &[u8], &str),
) -> laravel::Result<(String, String)> {
    let dek = open_owner_wrap(row, from.0, from.1)?;
    let aad = field_aad(
        owner.owner_type,
        &owner.owner_id.to_string(),
        &row.id.to_string(),
        row.purpose.as_deref().unwrap_or(""),
        to.0.version,
    );
    let crypto = |e: vault::VaultCryptoError| laravel::Error::msg(e.0);

    let (wrapped, check) = if row.wrap_mode == "sealed" {
        let wrapped = vault::seal_to_public_key(&to.0.public_key, &dek, &aad).map_err(crypto)?;
        let check = vault::open_seal(to.2, &to.0.public_key, &wrapped, &aad).map_err(crypto)?;
        (wrapped, check)
    } else {
        let wrapped = vault::wrap_with_crk(to.1, &dek, &aad).map_err(crypto)?;
        let check = vault::open_crk_wrap(to.1, &wrapped, &aad).map_err(crypto)?;
        (wrapped, check)
    };

    if check != dek {
        return Err(rotation_error("A rewrapped key did not verify."));
    }
    Ok((wrapped, aad))
}

async fn start(owner: VaultOwner<'_>, input: &RotationInput<'_>) -> laravel::Result<(VaultKey, VaultKey)> {
    db::transaction(async |_| {
        lock_vault_owner(owner.owner_type, owner.owner_id).await?;
        let owner_id = owner.owner_id.to_string();
        let (active, pending) = vault_rows(owner).await?;

        let active = active.filter(|a| a.private_key_wrapped.is_some()).ok_or_else(|| rotation_error("No active encryption key."))?;
        if !verifier_matches(input.old_crk, owner.owner_type, &owner_id, &active.verifier) {
            return Err(rotation_error("The current encryption key does not match."));
        }
        if verifier_matches(input.new_crk, owner.owner_type, &owner_id, &active.verifier) {
            return Err(rotation_error("Choose a new encryption key that differs from the current one."));
        }

        if let Some(pending) = pending {
            if !verifier_matches(input.new_crk, owner.owner_type, &owner_id, &pending.verifier) {
                return Err(rotation_error("A rotation is already in progress with a different key."));
            }
            let (owner_type, to_version) = (owner.owner_type, pending.version);
            let state: Option<String> = db::query!(
                "SELECT state FROM vault_rotations WHERE owner_type = {owner_type} AND owner_id = {owner.owner_id} AND to_version = {to_version}"
            )
            .scalar()
            .await?;
            if state.as_deref() == Some("cancelling") {
                return Err(rotation_error("This rotation is being cancelled."));
            }
            return Ok((active, pending));
        }

        let created = keys::insert_vault_key(NewVault {
            owner_type: owner.owner_type,
            owner_id: owner.owner_id,
            crk: input.new_crk,
            version: active.version + 1,
            status: "pending",
            kdf: input.kdf,
            kdf_salt: input.kdf_salt,
            kdf_params: input.kdf_params,
            key_pair: None,
        })
        .await?;

        let bridge_id = laravel::str::uuid();
        let aad = bridge_aad(owner.owner_type, owner.owner_id, bridge_id, active.version);
        let wrapped = vault::wrap_with_crk(input.old_crk, input.new_crk, &aad).map_err(|e| laravel::Error::msg(e.0))?;
        let (owner_type, owner_id, from_version, to_version) = (owner.owner_type, owner.owner_id, active.version, created.version);

        db::query!(
            "INSERT INTO data_keys (id, wrapped_key, key_source, wrap_mode, owner_type, owner_id, purpose, key_version, aad)
             VALUES ({bridge_id}, {wrapped}, 'customer', 'crk', {owner_type}, {owner_id}, {ROTATION_BRIDGE_PURPOSE}, {from_version}, {aad})"
        )
        .insert()
        .await?;
        db::query!(
            "INSERT INTO vault_rotations (owner_type, owner_id, from_version, to_version, state)
             VALUES ({owner_type}, {owner_id}, {from_version}, {to_version}, 'running')"
        )
        .insert()
        .await?;

        Ok((active, created))
    })
    .await
}

async fn rotate_batch(owner: VaultOwner<'_>, old_crk: &[u8], new_crk: &[u8], batch: i64) -> laravel::Result<u64> {
    db::transaction(async |_| {
        lock_vault_owner(owner.owner_type, owner.owner_id).await?;
        let (Some(active), Some(pending)) = vault_rows(owner).await? else { return Ok(0) };

        let rows = owned_at_version(owner, active.version, batch).await?;
        let pending_private = if rows.iter().any(|r| r.wrap_mode == "sealed") { private_key(&pending, new_crk)? } else { String::new() };

        for row in &rows {
            let (wrapped, aad) = rewrap(owner, row, (&active, old_crk), (&pending, new_crk, &pending_private))?;
            let (id, version, from) = (row.id, pending.version, active.version);
            db::query!("UPDATE data_keys SET wrapped_key = {wrapped}, key_version = {version}, aad = {aad} WHERE id = {id} AND key_version = {from}")
                .update()
                .await?;
        }

        if !rows.is_empty() {
            let (owner_type, owner_id, to_version, n) = (owner.owner_type, owner.owner_id, pending.version, rows.len() as i32);
            db::query!(
                "UPDATE vault_rotations SET rotated_count = rotated_count + {n}
                 WHERE owner_type = {owner_type} AND owner_id = {owner_id} AND to_version = {to_version}"
            )
            .update()
            .await?;
        }

        Ok(rows.len() as u64)
    })
    .await
}

/// Flips the active pointer once nothing is left on the old version. The row lock on the active
/// vault key waits for in-flight writers, which take a share lock on it, and makes later writers
/// fail rather than land on the retired version.
async fn try_switch(owner: VaultOwner<'_>, new_crk: &[u8]) -> laravel::Result<Option<u64>> {
    db::transaction(async |_| {
        lock_vault_owner(owner.owner_type, owner.owner_id).await?;
        let (active, pending) = vault_rows(owner).await?;
        let active = active.ok_or_else(|| rotation_error("No active encryption key."))?;

        let Some(pending) = pending else {
            // Another worker finished first, or the rotation was cancelled...
            if verifier_matches(new_crk, owner.owner_type, &owner.owner_id.to_string(), &active.verifier) {
                return Ok(Some(0));
            }
            return Err(rotation_error("The rotation was cancelled."));
        };

        let active_id = active.id;
        db::query!("SELECT id FROM vault_keys WHERE id = {active_id} FOR UPDATE").select().await?;
        if count_at_version(owner, active.version).await? > 0 {
            return Ok(None);
        }

        let now: Timestamp = laravel::now().into();
        let (owner_type, owner_id, pending_id, to_version) = (owner.owner_type, owner.owner_id, pending.id, pending.version);

        db::query!("UPDATE vault_keys SET status = 'retired', retired_at = {now}, private_key_wrapped = NULL WHERE id = {active_id}").update().await?;
        db::query!("UPDATE vault_keys SET status = 'active' WHERE id = {pending_id}").update().await?;
        db::query!("DELETE FROM data_keys WHERE owner_type = {owner_type} AND owner_id = {owner_id} AND purpose = {ROTATION_BRIDGE_PURPOSE}").delete().await?;
        db::query!("DELETE FROM vault_unlocks WHERE vault_key_id = {active_id}").delete().await?;

        // API keys carry a delegation of the retired key and can't be rewrapped without their
        // secret, so they're revoked and must be re-issued...
        let revoked = if owner_type == "organisation" {
            db::query!("UPDATE api_keys SET revoked_at = {now} WHERE vault_key_id = {active_id} AND revoked_at IS NULL").update().await?
        } else {
            db::query!("UPDATE candidate_api_keys SET revoked_at = {now} WHERE vault_key_id = {active_id} AND revoked_at IS NULL").update().await?
        };
        db::query!(
            "UPDATE vault_rotations SET state = 'complete', completed_at = {now}
             WHERE owner_type = {owner_type} AND owner_id = {owner_id} AND to_version = {to_version}"
        )
        .update()
        .await?;

        Ok(Some(revoked))
    })
    .await
}

pub async fn rotate(
    owner: VaultOwner<'_>,
    input: RotationInput<'_>,
    max_batches: u32,
) -> laravel::Result<RotationResult> {
    let (active, pending) = start(owner, &input).await?;
    let mut rotated = 0;

    for _ in 0..max_batches {
        let done = rotate_batch(owner, input.old_crk, input.new_crk, BATCH).await?;
        rotated += done;
        if done > 0 {
            continue;
        }
        if let Some(revoked_api_keys) = try_switch(owner, input.new_crk).await? {
            return Ok(RotationResult {
                from_version: active.version,
                to_version: pending.version,
                rotated,
                completed: true,
                revoked_api_keys,
            });
        }
    }

    Ok(RotationResult {
        from_version: active.version,
        to_version: pending.version,
        rotated,
        completed: false,
        revoked_api_keys: 0,
    })
}

pub async fn cancel(owner: VaultOwner<'_>, crk: &[u8]) -> laravel::Result<(u64, bool)> {
    let owner_id_text = owner.owner_id.to_string();
    let new_crk = db::transaction(async |_| {
        lock_vault_owner(owner.owner_type, owner.owner_id).await?;
        let (Some(active), Some(pending)) = vault_rows(owner).await? else { return Ok(None) };

        if !verifier_matches(crk, owner.owner_type, &owner_id_text, &active.verifier) {
            return Err(rotation_error("The current encryption key does not match."));
        }
        let bridge = DataKey::query()
            .filter(DataKey::owner_type.eq(owner.owner_type) & DataKey::owner_id.eq(owner.owner_id) & DataKey::purpose.eq(ROTATION_BRIDGE_PURPOSE))
            .first()
            .await?;
        let (bridge_id, wrapped) = match bridge {
            Some(DataKey { id, wrapped_key: Some(wrapped), .. }) => (id, wrapped),
            _ => return Err(rotation_error("The rotation bridge is missing; cancellation is unsafe.")),
        };
        let recovered = vault::open_crk_wrap(crk, &wrapped, &bridge_aad(owner.owner_type, owner.owner_id, bridge_id, active.version))
            .map_err(|_| rotation_error("The rotation bridge does not match the pending key."))?;
        if !verifier_matches(&recovered, owner.owner_type, &owner_id_text, &pending.verifier) {
            return Err(rotation_error("The rotation bridge does not match the pending key."));
        }

        let (owner_type, owner_id, to_version) = (owner.owner_type, owner.owner_id, pending.version);
        db::query!(
            "UPDATE vault_rotations SET state = 'cancelling' WHERE owner_type = {owner_type} AND owner_id = {owner_id} AND to_version = {to_version}"
        )
        .update()
        .await?;

        Ok(Some(recovered))
    })
    .await?;

    let Some(new_crk) = new_crk else { return Ok((0, false)) };
    let mut restored = 0;

    loop {
        let moved = db::transaction(async |_| {
            lock_vault_owner(owner.owner_type, owner.owner_id).await?;
            let (Some(active), Some(pending)) = vault_rows(owner).await? else { return Ok(0) };
            let rows = owned_at_version(owner, pending.version, BATCH).await?;
            let active_private = if rows.iter().any(|r| r.wrap_mode == "sealed") { private_key(&active, crk)? } else { String::new() };

            for row in &rows {
                let (wrapped, aad) = rewrap(owner, row, (&pending, &new_crk), (&active, crk, &active_private))?;
                let (id, version, from) = (row.id, active.version, pending.version);
                db::query!("UPDATE data_keys SET wrapped_key = {wrapped}, key_version = {version}, aad = {aad} WHERE id = {id} AND key_version = {from}")
                    .update()
                    .await?;
            }
            Ok(rows.len() as u64)
        })
        .await?;

        restored += moved;
        if moved == 0 {
            break;
        }
    }

    let cancelled = db::transaction(async |_| {
        lock_vault_owner(owner.owner_type, owner.owner_id).await?;
        let (_, Some(pending)) = vault_rows(owner).await? else { return Ok(false) };
        if count_at_version(owner, pending.version).await? > 0 {
            return Ok(false);
        }

        let now: Timestamp = laravel::now().into();
        let (owner_type, owner_id, pending_id, to_version) = (owner.owner_type, owner.owner_id, pending.id, pending.version);
        db::query!("DELETE FROM vault_keys WHERE id = {pending_id}").delete().await?;
        db::query!("DELETE FROM data_keys WHERE owner_type = {owner_type} AND owner_id = {owner_id} AND purpose = {ROTATION_BRIDGE_PURPOSE}").delete().await?;
        db::query!(
            "UPDATE vault_rotations SET state = 'cancelled', completed_at = {now}
             WHERE owner_type = {owner_type} AND owner_id = {owner_id} AND to_version = {to_version}"
        )
        .update()
        .await?;

        Ok(true)
    })
    .await?;

    Ok((restored, cancelled))
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RotationStatus {
    pub from_version: i32,
    pub to_version: i32,
    pub state: String,
    pub rotated: i32,
    pub remaining: i64,
}

/// Counts only, so it's safe to show in the UI.
pub async fn status(owner: VaultOwner<'_>) -> laravel::Result<Option<RotationStatus>> {
    let (_, Some(pending)) = vault_rows(owner).await? else {
        return Ok(None);
    };
    let (owner_type, owner_id, to_version) = (owner.owner_type, owner.owner_id, pending.version);
    let record = db::query!(
        "SELECT from_version, state, rotated_count FROM vault_rotations WHERE owner_type = {owner_type} AND owner_id = {owner_id} AND to_version = {to_version}"
    )
    .select_one()
    .await?;

    let (from_version, state, rotated) = match record {
        Some(row) => (
            row.try_get("from_version")?,
            row.try_get("state")?,
            row.try_get("rotated_count")?,
        ),
        None => (pending.version - 1, "running".to_owned(), 0),
    };

    Ok(Some(RotationStatus {
        from_version,
        to_version,
        state,
        rotated,
        remaining: count_at_version(owner, from_version).await?,
    }))
}

/// Rewraps legacy `LOCAL_KEK` field keys under the owner's customer key, in place. The key and
/// ciphertext don't change, so records stay readable at every step. Open drafts stay legacy
/// because their link responder still has to read them.
pub async fn migrate_legacy(owner: VaultOwner<'_>, crk: &[u8], max_batches: u32) -> laravel::Result<(u64, i64)> {
    const LEGACY_BATCH: i64 = 100;
    let mut migrated = 0;

    for _ in 0..max_batches {
        let moved = db::transaction(async |_| {
            lock_vault_owner(owner.owner_type, owner.owner_id).await?;
            let vault_key = keys::active_vault(owner.owner_type, owner.owner_id)
                .await?
                .filter(|v| verifier_matches(crk, owner.owner_type, &owner.owner_id.to_string(), &v.verifier))
                .ok_or_else(|| laravel::Error::msg("The encryption key does not match this vault."))?;

            let rows = legacy_rows(owner, LEGACY_BATCH).await?;
            for (id, wrapped, purpose) in &rows {
                let dek = keys::unwrap_legacy_dek(wrapped)?;
                let purpose = if owner.owner_type == "candidate" { purpose.clone() } else { "submission".to_owned() };
                let aad = field_aad(owner.owner_type, &owner.owner_id.to_string(), &id.to_string(), &purpose, vault_key.version);
                let rewrapped = vault::wrap_with_crk(crk, &dek, &aad).map_err(|e| laravel::Error::msg(e.0))?;
                if vault::open_crk_wrap(crk, &rewrapped, &aad).map_err(|e| laravel::Error::msg(e.0))? != dek {
                    return Err(laravel::Error::msg("A migrated key did not verify."));
                }

                let (owner_type, owner_id, version) = (owner.owner_type, owner.owner_id, vault_key.version);
                db::query!(
                    "UPDATE data_keys SET wrapped_key = {rewrapped}, key_source = 'customer', wrap_mode = 'crk', owner_type = {owner_type},
                       owner_id = {owner_id}, purpose = {purpose}, key_version = {version}, aad = {aad}
                     WHERE id = {id} AND shredded_at IS NULL AND key_source = 'local'"
                )
                .update()
                .await?;
            }
            Ok(rows.len() as i64)
        })
        .await?;

        migrated += moved as u64;
        if moved < LEGACY_BATCH {
            break;
        }
    }

    Ok((migrated, count_legacy(owner).await?))
}

async fn legacy_rows(owner: VaultOwner<'_>, limit: i64) -> laravel::Result<Vec<(Uuid, String, String)>> {
    let owner_id = owner.owner_id;
    let rows = if owner.owner_type == "candidate" {
        db::query!(
            "SELECT d.id, d.wrapped_key, w.type AS purpose FROM wallet_items w JOIN data_keys d ON d.id = w.dek_id
             WHERE w.candidate_account_id = {owner_id} AND (d.wrap_mode = 'legacy' OR d.key_source = 'local')
               AND d.shredded_at IS NULL AND d.wrapped_key IS NOT NULL
             LIMIT {limit} FOR UPDATE OF d"
        )
        .select()
        .await?
    } else {
        db::query!(
            "SELECT d.id, d.wrapped_key, v.field_id::text AS purpose FROM submission_values v
             JOIN submissions s ON s.id = v.submission_id JOIN requests r ON r.id = s.request_id
             JOIN data_keys d ON d.id = v.dek_id
             WHERE r.org_id = {owner_id} AND s.status <> 'started' AND (d.wrap_mode = 'legacy' OR d.key_source = 'local')
               AND d.shredded_at IS NULL AND d.wrapped_key IS NOT NULL
             LIMIT {limit} FOR UPDATE OF d"
        )
        .select()
        .await?
    };

    rows.iter()
        .map(|row| Ok((row.try_get("id")?, row.try_get("wrapped_key")?, row.try_get("purpose")?)))
        .collect()
}

pub async fn count_legacy(owner: VaultOwner<'_>) -> laravel::Result<i64> {
    let owner_id = owner.owner_id;
    let count = if owner.owner_type == "candidate" {
        db::query!(
            "SELECT count(*) FROM wallet_items w JOIN data_keys d ON d.id = w.dek_id
             WHERE w.candidate_account_id = {owner_id} AND (d.wrap_mode = 'legacy' OR d.key_source = 'local')
               AND d.shredded_at IS NULL AND d.wrapped_key IS NOT NULL"
        )
        .scalar::<i64>()
        .await?
    } else {
        db::query!(
            "SELECT count(*) FROM submission_values v JOIN submissions s ON s.id = v.submission_id
             JOIN requests r ON r.id = s.request_id JOIN data_keys d ON d.id = v.dek_id
             WHERE r.org_id = {owner_id} AND s.status <> 'started' AND (d.wrap_mode = 'legacy' OR d.key_source = 'local')
               AND d.shredded_at IS NULL AND d.wrapped_key IS NOT NULL"
        )
        .scalar::<i64>()
        .await?
    };

    Ok(count.unwrap_or(0))
}
