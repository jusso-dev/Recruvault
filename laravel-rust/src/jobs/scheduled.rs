//! Scheduled work that used to run as Inngest crons. Each runs per item, so one bad row is
//! isolated, retried, and countable rather than aborting the run.

use laravel::db;
use laravel::queue::{Queueable, job};
use laravel::str::Uuid;
use laravel::time::{SignedDuration, Timestamp};

use crate::audit::{self, Entry};
use crate::crypto::keys::generate_opaque_token;
use crate::domain::retention;
use crate::domain::tokens::app_url;
use crate::mail::{self, OrgSender};
use crate::models::{ActorType, JobRequest, Organisation};

fn now() -> Timestamp {
    laravel::now().into()
}

/// Purges one submission that retention made due.
#[derive(Queueable)]
pub struct PurgeSubmission {
    pub submission_id: Uuid,
}

#[job(tries = 4, backoff = [1.minutes(), 10.minutes()], name = "retention.purge-submission")]
impl PurgeSubmission {
    async fn handle(self) -> laravel::Result<()> {
        retention::purge_submission(self.submission_id, ActorType::System, None).await
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        tracing::error!(submission_id = %self.submission_id, %error, "submission purge permanently failed");
        audit::record(Entry::new(
            ActorType::System,
            None,
            "submission.purge_failed",
            "submission",
            Some(&self.submission_id.to_string()),
        ))
        .await
    }
}

pub async fn queue_retention_purges() -> laravel::Result<usize> {
    let due = retention::due_submission_ids().await?;
    for submission_id in &due {
        PurgeSubmission {
            submission_id: *submission_id,
        }
        .dispatch()
        .await?;
    }
    Ok(due.len())
}

/// Reminds a recipient whose link expires within 48 hours. Only the token's hash is stored, so a
/// fresh token is issued: the old link was about to stop working anyway.
#[derive(Queueable)]
pub struct SendExpiryReminder {
    pub access_token_id: Uuid,
}

#[job(tries = 3, backoff = [5.minutes()], name = "links.expiry-reminder")]
impl SendExpiryReminder {
    async fn handle(self) -> laravel::Result<()> {
        let id = self.access_token_id;
        let request_id: Option<Uuid> = db::query!("SELECT request_id FROM access_tokens WHERE id = {id}")
            .scalar()
            .await?;
        let Some(request) = (match request_id {
            Some(request_id) => JobRequest::find(request_id).await?,
            None => None,
        }) else {
            return Ok(());
        };
        if matches!(
            request.status,
            crate::models::RequestStatus::Closed | crate::models::RequestStatus::Archived
        ) {
            return Ok(());
        }
        let org = Organisation::find(request.org_id)
            .await?
            .ok_or_else(|| laravel::Error::msg("Organisation missing."))?;

        // Claiming reminder_sent_at first keeps a repeated run from sending twice...
        let (token, hash) = generate_opaque_token();
        let at = now();
        let Some(row) = db::query!(
            "UPDATE access_tokens SET token_hash = {hash}, reminder_sent_at = {at} WHERE id = {id} AND reminder_sent_at IS NULL
             RETURNING recipient_email, expires_at"
        )
        .select_one()
        .await?
        else {
            return Ok(());
        };

        let (email, expires_at): (String, Timestamp) = (row.try_get("recipient_email")?, row.try_get("expires_at")?);
        mail::send(mail::expiry_reminder(
            &email,
            &OrgSender::of(&org),
            &request.title,
            &app_url(&format!("/r/{token}")),
            expires_at,
        ))
        .await?;
        audit::record(
            Entry::new(
                ActorType::System,
                None,
                "link.reminder_sent",
                "access_token",
                Some(&id.to_string()),
            )
            .org(org.id),
        )
        .await
    }
}

pub async fn queue_expiry_reminders() -> laravel::Result<usize> {
    let at = now();
    let soon = at.checked_add(SignedDuration::from_hours(48)).unwrap_or(at);
    let due: Vec<Uuid> = db::query!(
        "SELECT id FROM access_tokens
         WHERE purpose = 'request_link' AND consumed_at IS NULL AND revoked_at IS NULL AND reminder_sent_at IS NULL
           AND expires_at < {soon} AND expires_at > {at}"
    )
    .select()
    .await?
    .iter()
    .map(|r| r.try_get("id"))
    .collect::<laravel::Result<_>>()?;

    for access_token_id in &due {
        SendExpiryReminder {
            access_token_id: *access_token_id,
        }
        .dispatch()
        .await?;
    }
    Ok(due.len())
}

/// The consumer ledger keeps one row per side effect forever otherwise; drop old ones.
pub async fn prune_ledger() -> laravel::Result<u64> {
    let before = now()
        .checked_sub(SignedDuration::from_hours(30 * 24))
        .unwrap_or_else(|_| now());
    db::query!("DELETE FROM outbox_events WHERE state IN ('consumed', 'published', 'dead') AND created_at < {before}")
        .delete()
        .await
}

/// Reminds the holder of an inactive clearance as its revalidation date nears: 12, 6, 3 and 1
/// month(s) before, once per threshold.
#[derive(Queueable)]
pub struct SendClearanceReminder {
    pub candidate_account_id: Uuid,
    pub revalidation_on: laravel::time::civil::Date,
    pub threshold_months: i32,
}

#[job(tries = 3, backoff = [5.minutes()], name = "clearance.revalidation-reminder")]
impl SendClearanceReminder {
    async fn handle(self) -> laravel::Result<()> {
        crate::domain::clearance::send_reminder(self.candidate_account_id, self.revalidation_on, self.threshold_months)
            .await
            .map(|_| ())
    }
}

pub async fn queue_clearance_reminders() -> laravel::Result<usize> {
    let due = crate::domain::clearance::due_reminders(crate::domain::clearance::today()).await?;
    for (candidate_account_id, revalidation_on, threshold_months) in &due {
        SendClearanceReminder {
            candidate_account_id: *candidate_account_id,
            revalidation_on: *revalidation_on,
            threshold_months: *threshold_months,
        }
        .dispatch()
        .await?;
    }
    Ok(due.len())
}
