//! Timesheet emails and reminders. Each send runs through the ledger, so a retried job or a
//! repeated scheduler run never sends the same reminder twice. Approval links are rebuilt from the
//! approval's ID, never queued.

use laravel::db;
use laravel::queue::{Queueable, job};
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::time::civil::Date;

use crate::domain::timesheets::{self, APPROVER_REMINDER_DAYS, OVERDUE_REMINDER_DAYS, format_quantity, period_label};
use crate::domain::tokens::{app_url, timesheet_approval_token};
use crate::jobs::ledger;
use crate::mail::timesheets::{
    ApprovalSummary, approval_reminder, approval_request, contractor_queried, contractor_reminder,
};
use crate::mail::{self, OrgSender};
use crate::models::{Organisation, Timesheet, TimesheetApproval, TimesheetSetup, TimesheetStatus};

fn now() -> Timestamp {
    laravel::now().into()
}

async fn org(id: Uuid) -> laravel::Result<Organisation> {
    Organisation::find(id)
        .await?
        .ok_or_else(|| laravel::Error::msg("Organisation missing."))
}

fn contractor_url(setup_id: Uuid, end: Date) -> String {
    app_url(&format!("/timesheets/{setup_id}?period={end}"))
}

/// Emails the approver the link for an open approval. Closed approvals are skipped.
pub async fn email_approver(approval_id: Uuid, reminder: bool) -> laravel::Result<()> {
    let Some(approval) = TimesheetApproval::find(approval_id).await? else {
        return Ok(());
    };
    if timesheets::check_approval(&approval).is_err() {
        return Ok(());
    }
    let Some(sheet) = Timesheet::find(approval.timesheet_id).await? else {
        return Ok(());
    };
    if sheet.status != TimesheetStatus::Submitted {
        return Ok(());
    }
    let Some(setup) = TimesheetSetup::find(sheet.setup_id).await? else {
        return Ok(());
    };
    let Some(placement) = timesheets::placement(setup.submission_id).await?.filter(|p| !p.purged) else {
        return Ok(());
    };

    let (token, hash) = timesheet_approval_token(approval.id);
    if hash != approval.token_hash {
        db::query!("UPDATE timesheet_approvals SET token_hash = {hash} WHERE id = {approval_id}")
            .update()
            .await?;
    }
    let approver = timesheets::approver(&setup).await?;
    let (first_name, period, total) = (
        placement.contractor_first_name(),
        period_label(sheet.period_end),
        format_quantity(sheet.total, setup.unit),
    );
    let summary = ApprovalSummary {
        contractor_first_name: &first_name,
        role_title: &placement.role_title,
        period: &period,
        total: &total,
    };
    let sender = OrgSender::of(&org(placement.org_id).await?);
    let link = app_url(&format!("/t/{token}"));
    let email = if reminder {
        approval_reminder(&approver.email, &sender, &summary, &link, approval.expires_at)
    } else {
        approval_request(&approver.email, &sender, &summary, &link, approval.expires_at)
    };
    mail::send(email).await?;
    Ok(())
}

/// Emails the contractor that a period is due today, or overdue.
pub async fn email_contractor(setup: &TimesheetSetup, end: Date, overdue: bool) -> laravel::Result<()> {
    let Some(placement) = timesheets::placement(setup.submission_id).await?.filter(|p| !p.purged) else {
        return Ok(());
    };
    let Some(email) = placement.contractor_email.clone() else {
        return Ok(());
    };
    let sender = OrgSender::of(&org(placement.org_id).await?);
    mail::send(contractor_reminder(
        &email,
        &sender,
        &placement.role_title,
        &period_label(end),
        overdue,
        &contractor_url(setup.id, end),
    ))
    .await?;
    Ok(())
}

/// Sends the approver their link once per approval.
#[derive(Queueable)]
pub struct SendApprovalRequest {
    pub approval_id: Uuid,
}

#[job(tries = 4, backoff = [30.seconds(), 2.minutes(), 10.minutes()], name = "timesheet.approval-request")]
impl SendApprovalRequest {
    async fn handle(self) -> laravel::Result<()> {
        let id = self.approval_id;
        ledger::once(&format!("timesheet/approval-request:{id}"), || {
            email_approver(id, false)
        })
        .await
        .map(|_| ())
    }
}

/// Tells the contractor the approver queried their timesheet, once per query.
#[derive(Queueable)]
pub struct NotifyContractorQueried {
    pub timesheet_id: Uuid,
}

#[job(tries = 4, backoff = [30.seconds(), 2.minutes()], name = "timesheet.queried")]
impl NotifyContractorQueried {
    async fn handle(self) -> laravel::Result<()> {
        let id = self.timesheet_id;
        let Some(sheet) = Timesheet::find(id).await? else {
            return Ok(());
        };
        let Some(setup) = TimesheetSetup::find(sheet.setup_id).await? else {
            return Ok(());
        };
        let Some(placement) = timesheets::placement(setup.submission_id).await?.filter(|p| !p.purged) else {
            return Ok(());
        };
        let Some(email) = placement.contractor_email.clone() else {
            return Ok(());
        };
        ledger::once(&format!("timesheet/queried:{id}"), || async {
            let sender = OrgSender::of(&org(placement.org_id).await?);
            mail::send(contractor_queried(
                &email,
                &sender,
                &placement.role_title,
                &period_label(sheet.period_end),
                &contractor_url(setup.id, sheet.period_end),
            ))
            .await?;
            Ok(())
        })
        .await
        .map(|_| ())
    }
}

/// One contractor reminder for one period: on its last day, or two days after it ended.
#[derive(Queueable)]
pub struct SendContractorReminder {
    pub setup_id: Uuid,
    pub period_end: Date,
    pub overdue: bool,
}

#[job(tries = 3, backoff = [5.minutes()], name = "timesheet.contractor-reminder")]
impl SendContractorReminder {
    async fn handle(self) -> laravel::Result<()> {
        let Some(setup) = TimesheetSetup::find(self.setup_id).await? else {
            return Ok(());
        };
        if timesheets::was_submitted(setup.id, self.period_end).await? {
            return Ok(());
        }
        let stage = if self.overdue { "overdue" } else { "due" };
        let key = format!("timesheet/contractor-reminder:{}:{}:{stage}", setup.id, self.period_end);
        let outcome = ledger::once(&key, || email_contractor(&setup, self.period_end, self.overdue)).await?;
        if outcome == ledger::Outcome::Ran {
            timesheets::audit_system(
                setup.org_id,
                "timesheet.reminder_sent",
                "timesheet_setup",
                &setup.id.to_string(),
            )
            .await?;
        }
        Ok(())
    }
}

/// Queues the contractor reminders due today: the period's last day, and two days after it ends,
/// each only while nothing has been submitted. A missed scheduler day still catches up within a
/// week.
pub async fn queue_contractor_reminders() -> laravel::Result<usize> {
    let today = timesheets::today();
    let mut queued = 0;
    for setup in timesheets::active_setups().await? {
        for end in timesheets::open_periods(&setup, today) {
            let overdue_from = timesheets::shift(end, OVERDUE_REMINDER_DAYS);
            let overdue = if today >= end && today < overdue_from {
                false
            } else if today >= overdue_from && today < timesheets::shift(overdue_from, 7) {
                true
            } else {
                continue;
            };
            if timesheets::was_submitted(setup.id, end).await? {
                continue;
            }
            SendContractorReminder {
                setup_id: setup.id,
                period_end: end,
                overdue,
            }
            .dispatch()
            .await?;
            queued += 1;
        }
    }
    Ok(queued)
}

/// One approver reminder stage (1 at two days, 2 at four days) for one approval.
#[derive(Queueable)]
pub struct SendApproverReminder {
    pub approval_id: Uuid,
    pub stage: i32,
}

#[job(tries = 3, backoff = [5.minutes()], name = "timesheet.approver-reminder")]
impl SendApproverReminder {
    async fn handle(self) -> laravel::Result<()> {
        let (id, stage) = (self.approval_id, self.stage);
        let Some(approval) = TimesheetApproval::find(id).await? else {
            return Ok(());
        };
        if timesheets::check_approval(&approval).is_err() || approval.reminders_sent >= stage {
            return Ok(());
        }
        let outcome = ledger::once(&format!("timesheet/approver-reminder:{id}:{stage}"), || {
            email_approver(id, true)
        })
        .await?;
        let at = now();
        db::query!(
            "UPDATE timesheet_approvals SET reminders_sent = GREATEST(reminders_sent, {stage}), last_reminded_at = {at}
             WHERE id = {id}"
        )
        .update()
        .await?;
        if outcome == ledger::Outcome::Ran {
            let org_id: Option<Uuid> = db::query!(
                "SELECT t.org_id FROM timesheets t JOIN timesheet_approvals a ON a.timesheet_id = t.id WHERE a.id = {id}"
            )
            .scalar()
            .await?;
            if let Some(org_id) = org_id {
                timesheets::audit_system(
                    org_id,
                    "timesheet.approval_reminder_sent",
                    "timesheet_approval",
                    &id.to_string(),
                )
                .await?;
            }
        }
        Ok(())
    }
}

/// Queues approver reminders for open links two and four days old. Past the second, the
/// recruiter's board flags the timesheet instead.
pub async fn queue_approver_reminders() -> laravel::Result<usize> {
    let at = now();
    let mut queued = 0;
    for (index, after) in APPROVER_REMINDER_DAYS.iter().enumerate().rev() {
        let stage = index as i32 + 1;
        let cutoff = timesheets::reminder_cutoff(*after);
        let due: Vec<Uuid> = db::query!(
            "SELECT a.id FROM timesheet_approvals a JOIN timesheets t ON t.id = a.timesheet_id
             WHERE a.decided_at IS NULL AND a.revoked_at IS NULL AND a.expires_at > {at} AND t.status = 'submitted'
               AND a.created_at <= {cutoff} AND a.reminders_sent < {stage}"
        )
        .select()
        .await?
        .iter()
        .map(|r| r.try_get("id"))
        .collect::<laravel::Result<_>>()?;
        for approval_id in due {
            SendApproverReminder { approval_id, stage }.dispatch().await?;
            queued += 1;
        }
    }
    Ok(queued)
}
