//! Talent pool upkeep: re-matching a role against its organisation's opt-ins, ending lapsed
//! grants, and one renewal reminder per term, 14 days before a grant ends.

use laravel::db;
use laravel::queue::{Queueable, job};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::audit::{self, Entry};
use crate::domain::talent_pool;
use crate::http::handlers::talent_pool::renewal_page;
use crate::mail::{self, OrgSender};
use crate::models::{ActorType, Organisation};

#[derive(Queueable)]
pub struct RefreshPoolSuggestions {
    pub request_id: Uuid,
}

#[job(tries = 3, backoff = [30.seconds(), 2.minutes()], name = "talent-pool.refresh-suggestions")]
impl RefreshPoolSuggestions {
    async fn handle(self) -> laravel::Result<()> {
        talent_pool::refresh_suggestions(self.request_id).await.map(|_| ())
    }
}

/// Emails a one-click renewal link that works until the grant itself ends.
#[derive(Queueable)]
pub struct SendPoolRenewalReminder {
    pub opt_in_id: Uuid,
}

#[job(tries = 3, backoff = [5.minutes()], name = "talent-pool.renewal-reminder")]
impl SendPoolRenewalReminder {
    async fn handle(self) -> laravel::Result<()> {
        let (id, at): (Uuid, Timestamp) = (self.opt_in_id, laravel::now().into());
        // Claiming reminder_sent_at first keeps a repeated run from sending twice...
        let Some(row) = db::query!(
            "UPDATE talent_pool_opt_ins SET reminder_sent_at = {at}
             WHERE id = {id} AND reminder_sent_at IS NULL AND revoked_at IS NULL AND expired_at IS NULL AND expires_at > {at}
             RETURNING org_id, expires_at, candidate_account_id"
        )
        .select_one()
        .await?
        else {
            return Ok(());
        };
        let (org_id, expires_at, account): (Uuid, Timestamp, Uuid) = (
            row.try_get("org_id")?,
            row.try_get("expires_at")?,
            row.try_get("candidate_account_id")?,
        );
        let Some(email) = db::query!(
            "SELECT u.email FROM candidate_accounts c JOIN \"user\" u ON u.id = c.user_id
             WHERE c.id = {account} AND u.erased_at IS NULL"
        )
        .scalar::<String>()
        .await?
        else {
            return Ok(());
        };
        let org = Organisation::find(org_id)
            .await?
            .ok_or_else(|| laravel::Error::msg("Organisation missing."))?;

        let link = laravel::url::temporary_signed_route(renewal_page, expires_at, id)?;
        mail::send(mail::talent_pool_renewal(
            &email,
            &OrgSender::of(&org),
            &link,
            expires_at,
        ))
        .await?;
        audit::record(
            Entry::new(
                ActorType::System,
                None,
                "talent_pool.reminder_sent",
                "talent_pool_opt_in",
                Some(&id.to_string()),
            )
            .org(org_id),
        )
        .await
    }
}

/// The daily run: lapse ended grants, then queue reminders for those ending within 14 days.
pub async fn queue_talent_pool_expiry() -> laravel::Result<(usize, usize)> {
    let expired = talent_pool::expire_lapsed().await?;
    let due = talent_pool::due_reminders().await?;
    for opt_in_id in &due {
        SendPoolRenewalReminder { opt_in_id: *opt_in_id }.dispatch().await?;
    }
    Ok((expired, due.len()))
}
