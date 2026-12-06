//! Placement reminders: margin step-downs (14 days ahead and on the day), labour hire licence
//! expiry (60, 30 and 7 days ahead), and the contractor's notice when their shared rate summary
//! changes. Each reminder claims its row before sending, so a repeated run never sends twice.

use laravel::db;
use laravel::queue::{Queueable, job};
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::time::civil::Date;

use crate::audit::{self, Entry};
use crate::domain::placements::{self, ContractorNotice, STEP_REMINDER_DAYS, days_between, due_reminder, today};
use crate::domain::tokens::app_url;
use crate::mail::{self, Email, escape};
use crate::models::{ActorType, LabourHireLicence};

fn now() -> Timestamp {
    laravel::now().into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepReminder {
    Before,
    OnTheDay,
}

/// Reminds the role's recruiter that a contract placement's margin is due to step down.
#[derive(Queueable)]
pub struct SendMarginStepReminder {
    pub step_id: Uuid,
    pub kind: StepReminder,
}

#[job(tries = 3, backoff = [5.minutes()], name = "placements.margin-step-reminder")]
impl SendMarginStepReminder {
    async fn handle(self) -> laravel::Result<()> {
        let (id, at) = (self.step_id, now());
        let claimed = match self.kind {
            StepReminder::Before => db::query!(
                "UPDATE placement_margin_steps SET reminded_before_at = {at}
                 WHERE id = {id} AND status = 'scheduled' AND reminded_before_at IS NULL RETURNING id"
            ),
            StepReminder::OnTheDay => db::query!(
                "UPDATE placement_margin_steps SET reminded_on_day_at = {at}
                 WHERE id = {id} AND status = 'scheduled' AND reminded_on_day_at IS NULL RETURNING id"
            ),
        }
        .select_one()
        .await?;
        if claimed.is_none() {
            return Ok(());
        }

        let Some(row) = db::query!(
            "SELECT st.effective_on, st.margin_basis_points, p.id AS placement_id, p.org_id, r.id AS request_id, r.title, u.email
             FROM placement_margin_steps st JOIN placements p ON p.id = st.placement_id
             JOIN submissions s ON s.id = p.submission_id JOIN requests r ON r.id = s.request_id
             JOIN \"user\" u ON u.id = r.created_by WHERE st.id = {id}"
        )
        .select_one()
        .await?
        else {
            return Ok(());
        };

        let effective_on: Date = row.try_get("effective_on")?;
        let margin = placements::format_basis_points(row.try_get("margin_basis_points")?);
        let title: String = row.try_get("title")?;
        let placement_id: Uuid = row.try_get("placement_id")?;
        let when = match self.kind {
            StepReminder::Before => format!("on {}", effective_on.strftime("%-d %B %Y")),
            StepReminder::OnTheDay => "today".to_owned(),
        };
        mail::send(Email {
            to: row.try_get("email")?,
            subject: format!("Margin step-down due {when} — {title}"),
            heading: "A contractor's margin is due to step down".into(),
            body: format!(
                "The agreed margin for the placement on <strong>{}</strong> drops to {margin} {when}. Update the charge rate with the client and payroll, then confirm the step in Recruvault so the contractor's summary stays accurate.",
                escape(&title)
            ),
            cta_label: Some("Open placement".into()),
            cta_url: Some(app_url(&format!("/dashboard/placements/{placement_id}"))),
            ..Email::default()
        })
        .await?;

        let action = match self.kind {
            StepReminder::Before => "placement.margin_step.reminder_sent",
            StepReminder::OnTheDay => "placement.margin_step.due_today_sent",
        };
        audit::record(
            Entry::new(
                ActorType::System,
                None,
                action,
                "placement_margin_step",
                Some(&id.to_string()),
            )
            .org(row.try_get("org_id")?),
        )
        .await
    }
}

/// Marks missed step-downs overdue, then queues the reminders due today. Dates are Sydney
/// calendar days.
pub async fn run_margin_steps() -> laravel::Result<usize> {
    let overdue = placements::mark_overdue_steps().await?;
    for (id, org_id) in &overdue {
        audit::record(
            Entry::new(
                ActorType::System,
                None,
                "placement.margin_step.overdue",
                "placement_margin_step",
                Some(&id.to_string()),
            )
            .org(*org_id),
        )
        .await?;
    }

    let today = today();
    let horizon = today
        .checked_add(laravel::time::SignedDuration::from_hours(24 * STEP_REMINDER_DAYS))
        .unwrap_or(today);
    let before: Vec<Uuid> = db::query!(
        "SELECT id FROM placement_margin_steps WHERE status = 'scheduled' AND reminded_before_at IS NULL
         AND effective_on > {today} AND effective_on <= {horizon}"
    )
    .select_as()
    .await?;
    let on_the_day: Vec<Uuid> = db::query!(
        "SELECT id FROM placement_margin_steps WHERE status = 'scheduled' AND reminded_on_day_at IS NULL AND effective_on = {today}"
    )
    .select_as()
    .await?;

    for step_id in &before {
        SendMarginStepReminder {
            step_id: *step_id,
            kind: StepReminder::Before,
        }
        .dispatch()
        .await?;
    }
    for step_id in &on_the_day {
        SendMarginStepReminder {
            step_id: *step_id,
            kind: StepReminder::OnTheDay,
        }
        .dispatch()
        .await?;
    }
    Ok(before.len() + on_the_day.len())
}

/// Reminds an organisation's owners and admins that a state labour hire licence expires soon.
#[derive(Queueable)]
pub struct SendLicenceExpiryReminder {
    pub licence_id: Uuid,
}

#[job(tries = 3, backoff = [5.minutes()], name = "placements.licence-expiry-reminder")]
impl SendLicenceExpiryReminder {
    async fn handle(self) -> laravel::Result<()> {
        let Some(licence) = LabourHireLicence::find(self.licence_id).await? else {
            return Ok(());
        };
        let days_left = days_between(today(), licence.expires_on);
        let Some(threshold) = due_reminder(days_left, licence.reminded_days) else {
            return Ok(());
        };
        let (id, previous) = (licence.id, licence.reminded_days);
        let claimed = db::query!(
            "UPDATE labour_hire_licences SET reminded_days = {threshold}
             WHERE id = {id} AND reminded_days IS NOT DISTINCT FROM {previous} RETURNING id"
        )
        .select_one()
        .await?;
        if claimed.is_none() {
            return Ok(());
        }

        let org_id = licence.org_id;
        let recipients: Vec<String> = db::query!(
            "SELECT u.email FROM memberships m JOIN \"user\" u ON u.id = m.user_id
             WHERE m.org_id = {org_id} AND m.role IN ('owner', 'admin') AND u.erased_at IS NULL"
        )
        .select_as()
        .await?;
        let state = licence.state.code();
        let expires = licence.expires_on.strftime("%-d %B %Y").to_string();
        for to in recipients {
            mail::send(Email {
                to,
                subject: format!("{state} labour hire licence expires {expires}"),
                heading: format!("Your {state} labour hire licence expires in {days_left} days"),
                body: format!(
                    "Licence {} expires on {expires}. A host that uses an unlicensed provider commits an offence, so renew it with the state authority and update the licence register in Recruvault.",
                    escape(&licence.licence_number)
                ),
                cta_label: Some("Open licence register".into()),
                cta_url: Some(app_url("/dashboard/placements")),
                ..Email::default()
            })
            .await?;
        }

        audit::record(
            Entry::new(
                ActorType::System,
                None,
                &format!("labour_hire_licence.reminder_{threshold}d_sent"),
                "labour_hire_licence",
                Some(&id.to_string()),
            )
            .org(org_id),
        )
        .await
    }
}

pub async fn queue_licence_reminders() -> laravel::Result<usize> {
    let today = today();
    let horizon = today
        .checked_add(laravel::time::SignedDuration::from_hours(24 * 60))
        .unwrap_or(today);
    let due: Vec<Uuid> = db::query!(
        "SELECT id FROM labour_hire_licences WHERE expires_on >= {today} AND expires_on <= {horizon}
         AND (reminded_days IS NULL OR reminded_days > 7)"
    )
    .select_as()
    .await?;
    for licence_id in &due {
        SendLicenceExpiryReminder {
            licence_id: *licence_id,
        }
        .dispatch()
        .await?;
    }
    Ok(due.len())
}

/// Tells a contractor their shared rate summary is available or changed. Amounts stay in the
/// app, behind sign-in; the email only says where to look.
#[derive(Queueable)]
pub struct NotifyContractorRates {
    pub placement_id: Uuid,
    pub notice: ContractorNotice,
}

#[job(tries = 3, backoff = [1.minutes(), 5.minutes()], name = "placements.notify-contractor")]
impl NotifyContractorRates {
    async fn handle(self) -> laravel::Result<()> {
        let id = self.placement_id;
        let Some(row) = db::query!(
            "SELECT u.email, r.title, o.name AS org_name FROM placements p JOIN submissions s ON s.id = p.submission_id
             JOIN candidate_accounts c ON c.id = s.candidate_account_id JOIN \"user\" u ON u.id = c.user_id
             JOIN requests r ON r.id = s.request_id JOIN organisations o ON o.id = p.org_id
             WHERE p.id = {id} AND p.shared_with_candidate_at IS NOT NULL AND u.erased_at IS NULL"
        )
        .select_one()
        .await?
        else {
            return Ok(());
        };
        let (title, org_name): (String, String) = (row.try_get("title")?, row.try_get("org_name")?);
        let (subject, heading, body) = match self.notice {
            ContractorNotice::Shared => (
                format!("Your rate summary — {title}"),
                "Your recruiter shared your rate summary".to_owned(),
                format!(
                    "{} shared the pay rate, margin, end date and any scheduled margin changes for <strong>{}</strong>. Sign in to Recruvault and open Applications to see them.",
                    escape(&org_name),
                    escape(&title)
                ),
            ),
            ContractorNotice::Updated => (
                format!("Your rate summary changed — {title}"),
                "Your rate summary changed".to_owned(),
                format!(
                    "{} changed the rates or margin schedule for <strong>{}</strong>. Sign in to Recruvault and open Applications to see the current summary.",
                    escape(&org_name),
                    escape(&title)
                ),
            ),
        };
        mail::send(Email {
            to: row.try_get("email")?,
            subject,
            heading,
            body,
            cta_label: Some("Open applications".into()),
            cta_url: Some(app_url("/roles?view=applications")),
            ..Email::default()
        })
        .await?;
        Ok(())
    }
}
