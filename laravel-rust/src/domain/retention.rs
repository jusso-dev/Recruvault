//! Retention and deletion. Deletion is a crypto-shred: one transaction revokes access, destroys
//! every data key for the record, queues each stored object for durable deletion, deletes the
//! rows, and records progress in `erasure_records`. A crash between steps leaves either nothing
//! changed or a durable record the scheduled jobs resume. A purged submission row survives with
//! `purged_at` set, so the audit trail keeps a metadata-only record after the data is gone.

use laravel::db;
use laravel::str::Uuid;
use laravel::time::{SignedDuration, Timestamp};

use crate::audit::{self, Entry};
use crate::crypto::keys;
use crate::documents::deletion;
use crate::domain::references;
use crate::models::ActorType;

/// Under purge-on-close, a role that never closes or expires is still capped at this many days
/// past each submission's own retention window.
pub const OPEN_ROLE_BACKSTOP_DAYS: i64 = 365;
const REDACTED: &str = "redacted";

fn now() -> Timestamp {
    laravel::now().into()
}

fn days(n: i64) -> SignedDuration {
    SignedDuration::from_hours(24 * n)
}

async fn open_erasure_record(subject_type: &str, subject_id: Uuid) -> laravel::Result<(Uuid, bool)> {
    let subject_id = subject_id.to_string();
    db::query!(
        "INSERT INTO erasure_records (subject_type, subject_id) VALUES ({subject_type}, {subject_id})
         ON CONFLICT (subject_type, subject_id) DO NOTHING"
    )
    .insert()
    .await?;
    let row = db::query!(
        "SELECT id, access_revoked_at IS NOT NULL AS revoked FROM erasure_records
         WHERE subject_type = {subject_type} AND subject_id = {subject_id} FOR UPDATE"
    )
    .select_one()
    .await?
    .expect("erasure record");
    Ok((row.try_get("id")?, row.try_get("revoked")?))
}

/// Network address and user agent aren't in the audit hash, so they clear without breaking it.
async fn scrub_audit_network_data(actor_type: &str, actor_id: &str) -> laravel::Result<()> {
    db::query!(
        "UPDATE audit_events SET ip = NULL, user_agent = NULL WHERE actor_type = {actor_type} AND actor_id = {actor_id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Shreds, queues, and deletes one submission's personal data inside the caller's transaction.
async fn purge_submission_rows(submission_id: Uuid, erasure_id: Uuid) -> laravel::Result<(i32, Option<Uuid>)> {
    let row = db::query!(
        "SELECT s.access_token_id, r.org_id FROM submissions s JOIN requests r ON r.id = s.request_id WHERE s.id = {submission_id}"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::Error::msg("Submission vanished during purge."))?;
    let (access_token_id, org_id): (Option<Uuid>, Option<Uuid>) =
        (row.try_get("access_token_id")?, row.try_get("org_id")?);
    let scope = org_id.map(|id| id.to_string());

    let value_keys: Vec<Uuid> =
        db::query!("SELECT DISTINCT dek_id FROM submission_values WHERE submission_id = {submission_id}")
            .select()
            .await?
            .iter()
            .map(|r| r.try_get("dek_id"))
            .collect::<laravel::Result<_>>()?;
    let docs = db::query!(
        "SELECT d.id, d.storage_key, d.dek_id FROM submission_documents sd JOIN documents d ON d.id = sd.document_id
         WHERE sd.submission_id = {submission_id}"
    )
    .select()
    .await?;

    for dek_id in value_keys {
        keys::shred_data_key(dek_id).await?;
    }
    db::query!("DELETE FROM submission_values WHERE submission_id = {submission_id}")
        .delete()
        .await?;
    crate::domain::clearance::purge_submission(submission_id).await?;
    db::query!("DELETE FROM submission_documents WHERE submission_id = {submission_id}")
        .delete()
        .await?;
    crate::domain::rfq::purge_submission(submission_id).await?;
    db::query!("DELETE FROM submission_fingerprints WHERE submission_id = {submission_id}")
        .delete()
        .await?;
    db::query!("UPDATE submission_signals SET review_note = NULL WHERE submission_id = {submission_id}")
        .update()
        .await?;
    crate::domain::courtesy::shred_feedback(submission_id).await?;
    for doc in &docs {
        if let Some(dek_id) = doc.try_get::<Option<Uuid>>("dek_id")? {
            keys::shred_data_key(dek_id).await?;
        }
        deletion::enqueue(
            &doc.try_get::<String>("storage_key")?,
            scope.as_deref(),
            Some(erasure_id),
        )
        .await?;
        let id: Uuid = doc.try_get("id")?;
        db::query!("DELETE FROM documents WHERE id = {id}").delete().await?;
    }

    // Consent evidence stays (notice version and time); the responder's address and contact
    // details on the link and its deliveries don't...
    db::query!("UPDATE consents SET ip = NULL WHERE submission_id = {submission_id}")
        .update()
        .await?;
    if let Some(token) = access_token_id {
        db::query!("UPDATE access_tokens SET recipient_email = {REDACTED}, recipient_phone = NULL, otp_hash = NULL WHERE id = {token}")
            .update()
            .await?;
        db::query!("UPDATE deliveries SET recipient = {REDACTED} WHERE access_token_id = {token}")
            .update()
            .await?;
        scrub_audit_network_data("link_responder", &token.to_string()).await?;
    }
    for referee_link in references::purge_for_submission(submission_id).await? {
        scrub_audit_network_data("link_responder", &referee_link.to_string()).await?;
    }
    crate::domain::timesheets::purge_for_submission(submission_id).await?;
    let at = now();
    db::query!("UPDATE submissions SET purged_at = {at}, responder_email = NULL WHERE id = {submission_id}")
        .update()
        .await?;

    Ok((docs.len() as i32, org_id))
}

pub async fn purge_submission(submission_id: Uuid, actor: ActorType, actor_id: Option<&str>) -> laravel::Result<()> {
    let outcome = db::transaction(async |_| {
        let purged: Option<bool> = db::query!("SELECT purged_at IS NOT NULL FROM submissions WHERE id = {submission_id} FOR UPDATE")
            .scalar()
            .await?;
        if purged != Some(false) {
            return Ok(None);
        }
        let (erasure_id, _) = open_erasure_record("submission", submission_id).await?;
        let (queued, org_id) = purge_submission_rows(submission_id, erasure_id).await?;
        let at = now();
        db::query!(
            "UPDATE erasure_records SET access_revoked_at = {at}, keys_shredded_at = {at}, cleanup_pending_at = {at}, objects_queued = {queued}
             WHERE id = {erasure_id}"
        )
        .update()
        .await?;
        Ok(Some((erasure_id, org_id)))
    })
    .await?;

    let Some((erasure_id, org_id)) = outcome else {
        return Ok(());
    };
    deletion::process(50, Some(erasure_id)).await?;
    deletion::complete_finished_erasures().await?;

    let mut entry = Entry::new(
        actor,
        actor_id,
        "submission.purged",
        "submission",
        Some(&submission_id.to_string()),
    );
    entry.org_id = org_id;
    audit::record(entry).await
}

/// When the scheduled purge will remove a submission under the organisation's current policy,
/// mirroring [`due_submission_ids`]. `None` when no date is known yet.
pub fn expected_purge_date(
    retention_days: i32,
    purge_on_close: bool,
    request_status: &str,
    closed_at: Option<Timestamp>,
    expires_at: Option<Timestamp>,
    submitted_at: Option<Timestamp>,
) -> Option<Timestamp> {
    let after = |from: Timestamp, n: i64| from.checked_add(days(n)).ok();
    let retention = retention_days as i64;
    if !purge_on_close {
        return submitted_at.and_then(|at| after(at, retention));
    }

    let mut dates = Vec::new();
    if let Some(closed) = closed_at.filter(|_| matches!(request_status, "closed" | "archived")) {
        dates.extend(after(closed, retention));
    }
    if closed_at.is_none()
        && let Some(expires) = expires_at
    {
        dates.extend(after(expires, retention));
    }
    if let Some(submitted) = submitted_at {
        dates.extend(after(submitted, retention + OPEN_ROLE_BACKSTOP_DAYS));
    }
    dates.into_iter().min()
}

/// Submission IDs due for purge across every organisation's policy, plus abandoned drafts.
pub async fn due_submission_ids() -> laravel::Result<Vec<Uuid>> {
    let at = now();
    let mut ids: Vec<Uuid> = Vec::new();

    let orgs = db::query!("SELECT id, retention_days, purge_on_close FROM organisations")
        .select()
        .await?;
    for org in &orgs {
        let (org_id, retention, purge_on_close): (Uuid, i32, bool) = (
            org.try_get("id")?,
            org.try_get("retention_days")?,
            org.try_get("purge_on_close")?,
        );
        let cutoff = at.checked_sub(days(retention as i64)).unwrap_or(at);
        let backstop = cutoff.checked_sub(days(OPEN_ROLE_BACKSTOP_DAYS)).unwrap_or(cutoff);

        let rows = if purge_on_close {
            db::query!(
                "SELECT s.id FROM submissions s JOIN requests r ON r.id = s.request_id
                 WHERE r.org_id = {org_id} AND s.purged_at IS NULL AND (
                   (r.status IN ('closed', 'archived') AND r.closed_at < {cutoff})
                   OR (r.closed_at IS NULL AND r.expires_at < {cutoff})
                   OR (s.submitted_at IS NOT NULL AND coalesce(s.submitted_at, s.created_at) < {backstop}))"
            )
            .select()
            .await?
        } else {
            db::query!(
                "SELECT s.id FROM submissions s JOIN requests r ON r.id = s.request_id
                 WHERE r.org_id = {org_id} AND s.purged_at IS NULL AND s.submitted_at IS NOT NULL AND s.submitted_at < {cutoff}"
            )
            .select()
            .await?
        };
        for row in &rows {
            ids.push(row.try_get("id")?);
        }
    }

    let drafts = db::query!(
        "SELECT s.id FROM submissions s JOIN access_tokens t ON t.id = s.access_token_id JOIN requests r ON r.id = s.request_id
         WHERE s.status = 'started' AND s.purged_at IS NULL
           AND (t.expires_at < {at} OR t.revoked_at IS NOT NULL OR r.status IN ('closed', 'archived'))"
    )
    .select()
    .await?;
    for row in &drafts {
        ids.push(row.try_get("id")?);
    }

    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

/// Deletes one wallet document: shred its key, queue its object, drop the row. Submissions that
/// already received a copy keep their own organisation-sealed envelope.
pub async fn delete_wallet_document(candidate_account_id: Uuid, document_id: Uuid) -> laravel::Result<bool> {
    db::transaction(async |_| {
        let Some(row) = db::query!(
            "SELECT storage_key, dek_id FROM wallet_documents WHERE id = {document_id} AND candidate_account_id = {candidate_account_id} FOR UPDATE"
        )
        .select_one()
        .await?
        else {
            return Ok(false);
        };
        if let Some(dek_id) = row.try_get::<Option<Uuid>>("dek_id")? {
            keys::shred_data_key(dek_id).await?;
        }
        deletion::enqueue(&row.try_get::<String>("storage_key")?, Some(&candidate_account_id.to_string()), None).await?;
        db::query!("DELETE FROM wallet_documents WHERE id = {document_id}").delete().await?;
        Ok(true)
    })
    .await
}

/// Sessions, credentials, passkeys, API keys, pending verifications, and identity. The user row
/// stays as a tombstone so the ID can never sign in again; it keeps no name, email or image.
async fn revoke_access(user_id: &str, candidate_account_id: Uuid) -> laravel::Result<()> {
    let at = now();
    db::query!(
        "UPDATE candidate_api_keys SET revoked_at = {at}, wrapped_vault_key = NULL
         WHERE candidate_account_id = {candidate_account_id} AND revoked_at IS NULL"
    )
    .update()
    .await?;
    db::query!("DELETE FROM sessions WHERE user_id = {user_id}")
        .delete()
        .await?;
    db::query!("DELETE FROM session WHERE user_id = {user_id}")
        .delete()
        .await?;
    db::query!("DELETE FROM account WHERE user_id = {user_id}")
        .delete()
        .await?;
    db::query!("DELETE FROM passkey WHERE user_id = {user_id}")
        .delete()
        .await?;

    let email: Option<String> = db::query!("SELECT email FROM \"user\" WHERE id = {user_id}")
        .scalar()
        .await?;
    if let Some(email) = email {
        db::query!(
            "DELETE FROM verification WHERE identifier = {email} OR strpos(value, {email}) > 0 OR value = {user_id}"
        )
        .delete()
        .await?;
    }
    let tombstone = format!("erased+{user_id}@erased.invalid");
    db::query!(
        "UPDATE \"user\" SET erased_at = {at}, updated_at = {at}, name = 'Deleted account', email = {tombstone},
           email_verified = false, image = NULL, password = NULL, remember_token = NULL
         WHERE id = {user_id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Full job-seeker account deletion in three resumable steps: revoke access; shred every key and
/// delete the career record; then delete stored objects through the queue. Safe to call again at
/// any point.
pub async fn erase_candidate(candidate_account_id: Uuid) -> laravel::Result<Option<Uuid>> {
    let record = db::transaction(async |_| {
        let owner: Option<String> =
            db::query!("SELECT user_id FROM candidate_accounts WHERE id = {candidate_account_id} FOR UPDATE")
                .scalar()
                .await?;
        let Some(user_id) = owner else {
            let subject = candidate_account_id.to_string();
            return db::query!(
                "SELECT id FROM erasure_records WHERE subject_type = 'candidate' AND subject_id = {subject}"
            )
            .scalar::<Uuid>()
            .await;
        };

        let (erasure_id, revoked) = open_erasure_record("candidate", candidate_account_id).await?;
        if !revoked {
            revoke_access(&user_id, candidate_account_id).await?;
            let at = now();
            db::query!("UPDATE erasure_records SET access_revoked_at = {at} WHERE id = {erasure_id}")
                .update()
                .await?;
        }
        Ok(Some(erasure_id))
    })
    .await?;
    let Some(erasure_id) = record else { return Ok(None) };

    let purged = db::transaction(async |_| {
        let exists = db::query!("SELECT 1 FROM candidate_accounts WHERE id = {candidate_account_id} FOR UPDATE").select_one().await?;
        if exists.is_none() {
            return Ok(None);
        }
        let owner = candidate_account_id.to_string();

        let item_keys: Vec<Uuid> = db::query!("SELECT dek_id FROM wallet_items WHERE candidate_account_id = {candidate_account_id}")
            .select()
            .await?
            .iter()
            .map(|r| r.try_get("dek_id"))
            .collect::<laravel::Result<_>>()?;
        for dek_id in item_keys {
            keys::shred_data_key(dek_id).await?;
        }
        let clearance_key: Option<Uuid> =
            db::query!("SELECT dek_id FROM clearance_records WHERE candidate_account_id = {candidate_account_id}")
                .scalar()
                .await?;
        if let Some(dek_id) = clearance_key {
            keys::shred_data_key(dek_id).await?;
        }

        let docs = db::query!("SELECT storage_key, dek_id FROM wallet_documents WHERE candidate_account_id = {candidate_account_id}")
            .select()
            .await?;
        for doc in &docs {
            if let Some(dek_id) = doc.try_get::<Option<Uuid>>("dek_id")? {
                keys::shred_data_key(dek_id).await?;
            }
            deletion::enqueue(&doc.try_get::<String>("storage_key")?, Some(&owner), Some(erasure_id)).await?;
        }

        let submissions: Vec<Uuid> = db::query!(
            "SELECT id FROM submissions WHERE candidate_account_id = {candidate_account_id} AND purged_at IS NULL"
        )
        .select()
        .await?
        .iter()
        .map(|r| r.try_get("id"))
        .collect::<laravel::Result<_>>()?;

        let mut queued = docs.len() as i32;
        let mut purged = Vec::new();
        for submission_id in submissions {
            let (count, org_id) = purge_submission_rows(submission_id, erasure_id).await?;
            queued += count;
            purged.push((submission_id, org_id));
        }

        let at = now();
        db::query!(
            "UPDATE vault_keys SET private_key_wrapped = NULL, status = 'shredded', retired_at = {at}
             WHERE owner_type = 'candidate' AND owner_id = {candidate_account_id}"
        )
        .update()
        .await?;
        db::query!("DELETE FROM wallet_shares WHERE candidate_account_id = {candidate_account_id}").delete().await?;
        db::query!("DELETE FROM wallet_items WHERE candidate_account_id = {candidate_account_id}").delete().await?;
        db::query!("DELETE FROM wallet_documents WHERE candidate_account_id = {candidate_account_id}").delete().await?;
        db::query!("DELETE FROM saved_roles WHERE candidate_account_id = {candidate_account_id}").delete().await?;
        scrub_audit_network_data("candidate", &owner).await?;
        // Cascades to the discovery profile, alert preferences, match ledger, and revoked keys...
        db::query!("DELETE FROM candidate_accounts WHERE id = {candidate_account_id}").delete().await?;
        db::query!(
            "UPDATE erasure_records SET keys_shredded_at = {at}, cleanup_pending_at = {at}, objects_queued = {queued} WHERE id = {erasure_id}"
        )
        .update()
        .await?;

        Ok(Some(purged))
    })
    .await?;

    deletion::process(50, Some(erasure_id)).await?;
    deletion::complete_finished_erasures().await?;

    if let Some(purged) = purged {
        let actor = candidate_account_id.to_string();
        for (submission_id, org_id) in purged {
            let mut entry = Entry::new(
                ActorType::Candidate,
                Some(&actor),
                "submission.purged",
                "submission",
                Some(&submission_id.to_string()),
            );
            entry.org_id = org_id;
            audit::record(entry).await?;
        }
        audit::record(Entry::new(
            ActorType::Candidate,
            Some(&actor),
            "candidate.erased",
            "candidate_account",
            Some(&actor),
        ))
        .await?;
    }

    Ok(Some(erasure_id))
}

/// Finishes erasures that stopped after access was revoked but before keys were shredded.
pub async fn resume_incomplete_erasures() -> laravel::Result<usize> {
    let stalled: Vec<Uuid> = db::query!(
        "SELECT subject_id FROM erasure_records WHERE subject_type = 'candidate' AND keys_shredded_at IS NULL"
    )
    .select()
    .await?
    .iter()
    .filter_map(|r| r.try_get::<String>("subject_id").ok()?.parse().ok())
    .collect();

    for id in &stalled {
        erase_candidate(*id).await?;
    }
    Ok(stalled.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: i64) -> Timestamp {
        Timestamp::UNIX_EPOCH.checked_add(days(day)).unwrap()
    }

    #[test]
    fn purge_dates_follow_the_policy() {
        assert_eq!(
            expected_purge_date(90, false, "open", None, None, Some(at(10))),
            Some(at(100))
        );
        assert_eq!(expected_purge_date(90, false, "open", None, None, None), None);
        assert_eq!(
            expected_purge_date(30, true, "closed", Some(at(50)), None, Some(at(10))),
            Some(at(80))
        );
        assert_eq!(
            expected_purge_date(30, true, "open", None, Some(at(20)), Some(at(10))),
            Some(at(50))
        );
        assert_eq!(
            expected_purge_date(30, true, "open", None, None, Some(at(10))),
            Some(at(10 + 30 + 365))
        );
    }
}
