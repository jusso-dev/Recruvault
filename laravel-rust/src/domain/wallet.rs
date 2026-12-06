//! The job seeker's career record: credentials (field-encrypted), reusable documents, the
//! consent ledger of what was shared, saved roles, applications, and opt-in discovery.

use laravel::db::{self, Json};
use laravel::str::Uuid;
use laravel::time::Timestamp;
use sha2::{Digest, Sha256};

use crate::access::guards::{CandidateContext, UnlockedVault};
use crate::audit::{self, Entry};
use crate::crypto::keys::{self, WrapSpec};
use crate::documents::envelope::{self, Protect, Wrap};
use crate::documents::scan;
use crate::documents::storage::Scope;
use crate::domain::fields::{self, UPLOAD_MAX_BYTES, WALLET_DOCUMENT_KINDS};
use crate::domain::retention;
use crate::http::RequestMeta;
use crate::models::{ActorType, WalletItem};

fn now() -> Timestamp {
    laravel::now().into()
}

fn refuse(message: &str) -> laravel::Error {
    laravel::abort_with(422, message)
}

async fn audit_candidate(
    ctx: &CandidateContext,
    action: &str,
    target_type: &str,
    target_id: Option<String>,
    org_id: Option<Uuid>,
) -> laravel::Result<()> {
    let actor = ctx.candidate_account_id.to_string();
    let mut entry = Entry::new(
        ActorType::Candidate,
        Some(&actor),
        action,
        target_type,
        target_id.as_deref(),
    )
    .meta(&RequestMeta::current());
    entry.org_id = org_id;
    audit::record(entry).await
}

/// Creates or replaces a credential. Replacing shreds the old key so the old value is gone.
pub async fn upsert_item(
    ctx: &CandidateContext,
    vault: &UnlockedVault,
    kind: &str,
    value: &str,
) -> laravel::Result<()> {
    if !fields::wallet_item_types().any(|f| f.wallet_type == Some(kind)) {
        return Err(refuse("Unknown credential type."));
    }
    let value = value.trim();
    if value.is_empty() {
        return Err(refuse("A value is required."));
    }

    let owner = ctx.candidate_account_id;
    let existing = WalletItem::query()
        .filter(WalletItem::candidate_account_id.eq(owner) & WalletItem::kind.eq(kind))
        .first()
        .await?;
    let (encrypted, dek_id) = keys::encrypt_field(
        value,
        &WrapSpec::Crk {
            crk: vault.crk.clone(),
            owner_type: "candidate".into(),
            owner_id: owner,
            purpose: kind.into(),
            key_version: vault.vault_version,
        },
    )
    .await?;

    let at = now();
    match &existing {
        Some(item) => {
            let id = item.id;
            db::query!("UPDATE wallet_items SET value_encrypted = {encrypted}, dek_id = {dek_id}, updated_at = {at} WHERE id = {id}").update().await?;
            keys::shred_data_key(item.dek_id).await?;
        }
        None => {
            db::query!("INSERT INTO wallet_items (candidate_account_id, type, value_encrypted, dek_id) VALUES ({owner}, {kind}, {encrypted}, {dek_id})")
                .insert()
                .await?;
        }
    }

    let action = if existing.is_some() {
        "wallet_item.updated"
    } else {
        "wallet_item.created"
    };
    audit_candidate(ctx, action, "wallet_item", existing.map(|i| i.id.to_string()), None).await
}

pub async fn delete_item(ctx: &CandidateContext, id: Uuid) -> laravel::Result<()> {
    let item = WalletItem::find(id)
        .await?
        .filter(|i| i.candidate_account_id == ctx.candidate_account_id)
        .ok_or_else(|| laravel::abort_with(404, "Not found."))?;

    keys::shred_data_key(item.dek_id).await?;
    db::query!("DELETE FROM wallet_items WHERE id = {id}").delete().await?;
    audit_candidate(ctx, "wallet_item.deleted", "wallet_item", Some(id.to_string()), None).await
}

/// Uploads a reusable career document. Identity and background-check documents aren't accepted.
pub async fn upload_document(
    ctx: &CandidateContext,
    vault: &UnlockedVault,
    kind: &str,
    file_name: &str,
    bytes: Vec<u8>,
) -> laravel::Result<Uuid> {
    if !WALLET_DOCUMENT_KINDS.iter().any(|(k, _)| *k == kind) {
        return Err(refuse("Unknown document type."));
    }
    if bytes.is_empty() {
        return Err(refuse("Choose a file to upload."));
    }
    if bytes.len() > UPLOAD_MAX_BYTES {
        return Err(refuse("File exceeds 15 MB."));
    }
    let sniffed = scan::sniff(&bytes)
        .filter(|t| fields::allowed_types_for_wallet_document(kind).contains(t))
        .ok_or_else(|| refuse("Use a PDF or Word document for this career document."))?;

    let owner = ctx.candidate_account_id;
    let checksum = hex::encode(Sha256::digest(&bytes));
    let protected = envelope::protect(Protect {
        bytes: &bytes,
        owner_type: "candidate",
        owner_id: owner,
        purpose: kind,
        document_id: None,
        key_version: vault.vault_version,
        wrap: Wrap::Crk(&vault.crk),
        scope: Scope::Wallet,
    })
    .await?;

    let (id, key, dek_id, version) = (
        protected.document_id,
        protected.storage_key.clone(),
        protected.dek_id,
        protected.envelope_version,
    );
    let stored = async {
        envelope::put(&key, protected.ciphertext).await?;
        db::query!(
            "INSERT INTO wallet_documents (id, candidate_account_id, kind, file_name, content_type, original_content_type, storage_key, checksum, dek_id, envelope_version, scan_status)
             VALUES ({id}, {owner}, {kind}, {file_name}, 'application/octet-stream', {sniffed}, {key}, {checksum}, {dek_id}, {version}, 'clean')"
        )
        .insert()
        .await
    }
    .await;

    // The row didn't commit: shred the key and queue the object durably...
    if let Err(error) = stored {
        if let Err(cleanup) = envelope::discard(&[(key, dek_id)], Some(&owner.to_string())).await {
            tracing::error!(error = %cleanup, "wallet upload compensation failed; the reconciler will collect");
        }
        return Err(error);
    }

    audit_candidate(
        ctx,
        "wallet_document.uploaded",
        "wallet_document",
        Some(id.to_string()),
        None,
    )
    .await?;
    Ok(id)
}

pub async fn delete_document(ctx: &CandidateContext, id: Uuid) -> laravel::Result<()> {
    if !retention::delete_wallet_document(ctx.candidate_account_id, id).await? {
        return Err(laravel::abort_with(404, "Not found."));
    }
    audit_candidate(
        ctx,
        "wallet_document.deleted",
        "wallet_document",
        Some(id.to_string()),
        None,
    )
    .await
}

/// Records that the seeker withdrew a share. A ledger entry only: the organisation's submitted
/// copy stays until its retention policy purges it, and the wallet page says so.
pub async fn revoke_share(ctx: &CandidateContext, id: Uuid) -> laravel::Result<()> {
    let owner = ctx.candidate_account_id;
    let revoked: Option<bool> = db::query!(
        "SELECT revoked_at IS NOT NULL FROM wallet_shares WHERE id = {id} AND candidate_account_id = {owner}"
    )
    .scalar()
    .await?;
    match revoked {
        None => Err(laravel::abort_with(404, "Not found.")),
        Some(true) => Ok(()),
        Some(false) => {
            let at = now();
            db::query!("UPDATE wallet_shares SET revoked_at = {at} WHERE id = {id}")
                .update()
                .await?;
            audit_candidate(ctx, "wallet_share.revoked", "wallet_share", Some(id.to_string()), None).await
        }
    }
}

/// Only listed roles can be saved, so an arbitrary ID can't confirm an unlisted role exists.
pub async fn toggle_saved_role(ctx: &CandidateContext, request_id: Uuid) -> laravel::Result<bool> {
    let listed = db::query!("SELECT 1 FROM requests WHERE id = {request_id} AND listed = true")
        .select_one()
        .await?;
    if listed.is_none() {
        return Err(laravel::abort_with(404, "Role not found."));
    }

    let owner = ctx.candidate_account_id;
    let removed =
        db::query!("DELETE FROM saved_roles WHERE candidate_account_id = {owner} AND request_id = {request_id}")
            .delete()
            .await?;
    if removed > 0 {
        return Ok(false);
    }
    db::query!("INSERT INTO saved_roles (candidate_account_id, request_id) VALUES ({owner}, {request_id}) ON CONFLICT DO NOTHING")
        .insert()
        .await?;
    Ok(true)
}

/// Withdraws one of the seeker's applications. Only the status changes; the organisation keeps
/// the record under its retention schedule.
pub async fn withdraw(ctx: &CandidateContext, submission_id: Uuid) -> laravel::Result<()> {
    let (owner, at) = (ctx.candidate_account_id, now());
    let withdrawable = [
        "received",
        "under_review",
        "shortlisted",
        "interview",
        "offer",
        "accepted",
        "follow_up",
    ];
    let org_id: Option<Uuid> = db::query!(
        "UPDATE submissions s SET status = 'withdrawn', updated_at = {at} FROM requests r
         WHERE s.id = {submission_id} AND s.candidate_account_id = {owner} AND s.status IN ({...withdrawable}) AND r.id = s.request_id
         RETURNING r.org_id"
    )
    .scalar()
    .await?;
    let org_id = org_id.ok_or_else(|| refuse("This application cannot be withdrawn."))?;

    audit_candidate(
        ctx,
        "submission.status.withdrawn",
        "submission",
        Some(submission_id.to_string()),
        Some(org_id),
    )
    .await
}

pub struct DiscoveryInput {
    pub discoverable: bool,
    pub clearance_level: Option<String>,
    pub location: Option<String>,
    pub skills: String,
}

/// Opts into, or out of, recruiter discovery. Only facts entered here are ever exposed, and only
/// behind an opaque handle; wallet ciphertext and documents are never read.
pub async fn upsert_discovery(ctx: &CandidateContext, input: DiscoveryInput) -> laravel::Result<()> {
    let owner = ctx.candidate_account_id;
    let skills: Vec<String> = input
        .skills
        .split(',')
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .take(30)
        .collect();
    let existing: Option<String> =
        db::query!("SELECT handle FROM discovery_profiles WHERE candidate_account_id = {owner}")
            .scalar()
            .await?;
    let handle = existing.unwrap_or_else(|| format!("cand_{}", hex::encode(crate::crypto::vault::random_bytes::<5>())));
    let (clearance, location) = (
        input
            .clearance_level
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty()),
        input.location.map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()),
    );
    let (discoverable, skills, at) = (input.discoverable, Json(skills), now());

    // Citizenship and right-to-work stay in the schema for compatibility but are always cleared...
    db::query!(
        "INSERT INTO discovery_profiles (candidate_account_id, handle, discoverable, clearance_level, citizenship, right_to_work, skills, location, updated_at)
         VALUES ({owner}, {handle}, {discoverable}, {clearance}, NULL, NULL, {skills}, {location}, {at})
         ON CONFLICT (candidate_account_id) DO UPDATE SET discoverable = EXCLUDED.discoverable, clearance_level = EXCLUDED.clearance_level,
           citizenship = NULL, right_to_work = NULL, skills = EXCLUDED.skills, location = EXCLUDED.location, updated_at = EXCLUDED.updated_at"
    )
    .insert()
    .await?;

    let action = if discoverable {
        "discovery.enabled"
    } else {
        "discovery.updated"
    };
    audit_candidate(ctx, action, "discovery_profile", Some(owner.to_string()), None).await
}
