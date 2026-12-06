//! Side effects behind queued deliveries. Each runs through the ledger, so a retried job never
//! sends a second invitation, SMS, or recruiter alert. Links are rebuilt here, never queued.

use laravel::db;
use laravel::queue::{Queueable, job};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::audit::{self, Entry};
use crate::crypto::keys;
use crate::domain::tokens::{app_url, delivery_link_token, invitation_link_token};
use crate::jobs::ledger::{self, Outcome};
use crate::mail::{self, OrgSender};
use crate::models::{ActorType, Organisation};

fn now() -> Timestamp {
    laravel::now().into()
}

/// Delivers a queued secure link by email, and SMS when a phone was given.
#[derive(Queueable)]
pub struct DeliverRequest {
    pub request_id: Uuid,
    pub delivery_id: Uuid,
}

#[job(tries = 4, backoff = [30.seconds(), 2.minutes(), 10.minutes()], name = "request.deliver")]
impl DeliverRequest {
    async fn handle(self) -> laravel::Result<()> {
        send_email(self.delivery_id).await?;
        send_sms(self.delivery_id).await?;
        Ok(())
    }

    /// Retries are exhausted: mark what's still queued failed so the recruiter isn't told the
    /// candidate received a link they didn't.
    async fn failed(self, _error: &laravel::Error) -> laravel::Result<()> {
        let delivery_id = self.delivery_id;
        let at = now();
        db::query!(
            "UPDATE deliveries SET status = 'failed', updated_at = {at}
             WHERE access_token_id = (SELECT access_token_id FROM deliveries WHERE id = {delivery_id}) AND status = 'queued'"
        )
        .update()
        .await?;

        let request_id = self.request_id;
        let org_id: Option<Uuid> = db::query!("SELECT org_id FROM requests WHERE id = {request_id}")
            .scalar()
            .await?;
        let mut entry = Entry::new(
            ActorType::System,
            None,
            "delivery.failed",
            "request",
            Some(&request_id.to_string()),
        );
        entry.org_id = org_id;
        audit::record(entry).await
    }
}

struct Loaded {
    status: String,
    recipient: String,
    access_token_id: Uuid,
    token_hash: String,
    phone: Option<String>,
    expires_at: Timestamp,
    closed: bool,
    request_id: Uuid,
    request_title: String,
    org: Organisation,
}

async fn load(delivery_id: Uuid) -> laravel::Result<Option<Loaded>> {
    let Some(row) = db::query!(
        "SELECT d.status, d.recipient, t.id AS access_token_id, t.token_hash, t.recipient_phone, t.expires_at,
                (t.revoked_at IS NOT NULL OR t.consumed_at IS NOT NULL) AS closed, r.id AS request_id, r.title, r.org_id
         FROM deliveries d JOIN access_tokens t ON t.id = d.access_token_id JOIN requests r ON r.id = d.request_id
         WHERE d.id = {delivery_id}"
    )
    .select_one()
    .await?
    else {
        return Ok(None);
    };

    let org = Organisation::find(row.try_get::<Uuid>("org_id")?)
        .await?
        .ok_or_else(|| laravel::Error::msg("Organisation missing."))?;
    Ok(Some(Loaded {
        status: row.try_get("status")?,
        recipient: row.try_get("recipient")?,
        access_token_id: row.try_get("access_token_id")?,
        token_hash: row.try_get("token_hash")?,
        phone: row.try_get("recipient_phone")?,
        expires_at: row.try_get("expires_at")?,
        closed: row.try_get("closed")?,
        request_id: row.try_get("request_id")?,
        request_title: row.try_get("title")?,
        org,
    }))
}

/// Fails closed when the organisation has no usable vault: nothing is sent and the queued
/// deliveries are marked failed. Retrying can't fix this.
async fn vault_blocks(loaded: &Loaded) -> laravel::Result<bool> {
    let usable = keys::active_vault("organisation", loaded.org.id)
        .await?
        .is_some_and(|v| v.private_key_wrapped.is_some());
    if usable {
        return Ok(false);
    }
    let (token, at) = (loaded.access_token_id, now());
    db::query!("UPDATE deliveries SET status = 'failed', updated_at = {at} WHERE access_token_id = {token} AND status = 'queued'")
        .update()
        .await?;
    Ok(true)
}

/// Rebuilds the link, re-pinning the hash if the link secret changed since queueing.
async fn link_for(loaded: &Loaded) -> laravel::Result<String> {
    let (token, hash) = delivery_link_token(loaded.access_token_id);
    if hash != loaded.token_hash {
        let id = loaded.access_token_id;
        db::query!("UPDATE access_tokens SET token_hash = {hash} WHERE id = {id}")
            .update()
            .await?;
    }
    Ok(app_url(&format!("/r/{token}")))
}

pub async fn send_email(delivery_id: Uuid) -> laravel::Result<()> {
    let Some(loaded) = load(delivery_id).await? else {
        return Ok(());
    };
    if loaded.closed || loaded.status != "queued" || vault_blocks(&loaded).await? {
        return Ok(());
    }

    ledger::once(&format!("request/send:{delivery_id}:email"), || async {
        let link = link_for(&loaded).await?;
        let email = mail::request_invite(&loaded.recipient, &OrgSender::of(&loaded.org), &loaded.request_title, &link, Some(loaded.expires_at));
        // None means suppressed, or no provider in development: not delivered...
        let message_id = mail::send(email).await?;
        let status = if message_id.is_some() { "sent" } else { "failed" };
        let at = now();
        db::query!(
            "UPDATE deliveries SET status = {status}, provider_message_id = {message_id}, updated_at = {at} WHERE id = {delivery_id} AND status = 'queued'"
        )
        .update()
        .await?;
        Ok(())
    })
    .await?;

    Ok(())
}

pub async fn send_sms(delivery_id: Uuid) -> laravel::Result<()> {
    let Some(loaded) = load(delivery_id).await? else {
        return Ok(());
    };
    let Some(phone) = loaded.phone.clone().filter(|_| !loaded.closed) else {
        return Ok(());
    };
    if vault_blocks(&loaded).await? {
        return Ok(());
    }

    ledger::once(&format!("request/send:{delivery_id}:sms"), || async {
        let (token, request_id) = (loaded.access_token_id, loaded.request_id);
        let existing =
            db::query!("SELECT id, status FROM deliveries WHERE access_token_id = {token} AND channel = 'sms'")
                .select_one()
                .await?;
        let (sms_id, status): (Uuid, String) = match existing {
            Some(row) => (row.try_get("id")?, row.try_get("status")?),
            None => {
                let id = db::query!(
                    "INSERT INTO deliveries (request_id, access_token_id, channel, recipient, status)
                     VALUES ({request_id}, {token}, 'sms', {phone}, 'queued') RETURNING id"
                )
                .scalar::<Uuid>()
                .await?
                .expect("inserted delivery");
                (id, "queued".into())
            }
        };
        if status != "queued" {
            return Ok(());
        }

        let message = format!(
            "{} sent you a secure request via Recruvault: {}",
            loaded.org.name,
            link_for(&loaded).await?
        );
        let sent = crate::sms::send(loaded.org.id, &phone, &message).await?;
        let (status, at) = (if sent { "sent" } else { "failed" }, now());
        db::query!("UPDATE deliveries SET status = {status}, updated_at = {at} WHERE id = {sms_id}")
            .update()
            .await?;
        Ok(())
    })
    .await?;

    Ok(())
}

/// Emails a teammate invitation once. Closed invitations are skipped.
#[derive(Queueable)]
pub struct DeliverInvitation {
    pub invitation_id: Uuid,
}

#[job(tries = 4, backoff = [30.seconds(), 2.minutes()], name = "invitation.deliver")]
impl DeliverInvitation {
    async fn handle(self) -> laravel::Result<()> {
        let id = self.invitation_id;
        let Some(row) = db::query!(
            "SELECT i.email, i.role, i.token_hash, i.expires_at, i.org_id, u.name AS inviter
             FROM org_invitations i LEFT JOIN \"user\" u ON u.id = i.invited_by
             WHERE i.id = {id} AND i.accepted_at IS NULL AND i.revoked_at IS NULL"
        )
        .select_one()
        .await?
        else {
            return Ok(());
        };
        let expires_at: Timestamp = row.try_get("expires_at")?;
        if expires_at <= now() {
            return Ok(());
        }
        let org = Organisation::find(row.try_get::<Uuid>("org_id")?)
            .await?
            .ok_or_else(|| laravel::Error::msg("Organisation missing."))?;

        ledger::once(&format!("org-invite/send:{id}"), || async {
            let (token, hash) = invitation_link_token(id);
            if hash != row.try_get::<String>("token_hash")? {
                db::query!("UPDATE org_invitations SET token_hash = {hash} WHERE id = {id}")
                    .update()
                    .await?;
            }
            let (email, role, inviter): (String, String, Option<String>) =
                (row.try_get("email")?, row.try_get("role")?, row.try_get("inviter")?);
            let message = mail::org_invitation(
                &email,
                &OrgSender::of(&org),
                &role,
                inviter.as_deref(),
                &app_url(&format!("/invite/{token}")),
                expires_at,
            );
            mail::send(message).await?;
            Ok(())
        })
        .await
        .map(|_: Outcome| ())
    }
}

/// Tells the role's owner an application arrived, once per submission.
#[derive(Queueable)]
pub struct NotifySubmissionReceived {
    pub submission_id: Uuid,
}

#[job(tries = 4, backoff = [30.seconds(), 2.minutes()], name = "submission.notify")]
impl NotifySubmissionReceived {
    async fn handle(self) -> laravel::Result<()> {
        let id = self.submission_id;
        let Some(row) = db::query!(
            "SELECT r.id AS request_id, r.title, u.email FROM submissions s JOIN requests r ON r.id = s.request_id
             JOIN \"user\" u ON u.id = r.created_by WHERE s.id = {id}"
        )
        .select_one()
        .await?
        else {
            return Ok(());
        };

        ledger::once(&format!("submission/received:{id}"), || async {
            let request_id: Uuid = row.try_get("request_id")?;
            let url = app_url(&format!("/dashboard/requests/{request_id}/submissions/{id}"));
            mail::send(mail::recruiter_submission_alert(
                &row.try_get::<String>("email")?,
                &row.try_get::<String>("title")?,
                &url,
            ))
            .await?;
            Ok(())
        })
        .await
        .map(|_| ())
    }
}
