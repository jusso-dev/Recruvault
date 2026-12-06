//! The candidate courtesy guarantee. An application left without a stage change for the
//! organisation's deadline gets a "still in progress" update, a move to "not progressing" gets a
//! respectful close-out (optionally held for 24 hours so it can be undone), and reviewers sitting
//! on a shared application are nudged. Every send is logged per submission, so it is sent once
//! and shown to the recruiter, and audited as metadata only.

use std::collections::HashMap;

use laravel::db;
use laravel::str::Uuid;
use laravel::time::{SignedDuration, Timestamp, civil, tz};
use serde::Serialize;

use crate::access::guards::{Denied, OrgContext, UnlockedVault};
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::crypto::keys::{self, KeyMaterial, WrapSpec};
use crate::domain::review::assert_submission_access;
use crate::domain::tokens::app_url;
use crate::http::RequestMeta;
use crate::jobs::courtesy::SendCourtesyMessage;
use crate::mail::{self, Email, OrgSender, escape, from_address};
use crate::models::{
    ActorType, CourtesyKind, CourtesyMessage, CourtesySettings, CourtesyStatus, JobRequest, Organisation,
    Recommendation, Submission, SubmissionStatus,
};

pub const DEFAULT_CANDIDATE_DEADLINE_DAYS: i32 = 10;
pub const DEFAULT_REVIEWER_DEADLINE_DAYS: i32 = 3;
pub const MAX_REVIEWER_NUDGES: i32 = 3;
const HOLD: SignedDuration = SignedDuration::from_hours(24);
const TIMEZONE: &str = "Australia/Sydney";

pub const DEFAULT_IN_PROGRESS_TEMPLATE: &str = "Hi {first_name},

Thank you for applying for {role_title} with {org_name}. We haven't forgotten you: your application is still being considered, and we will let you know as soon as there is news.

Thanks for your patience.
{org_name}";

pub const DEFAULT_NOT_PROGRESSING_TEMPLATE: &str = "Hi {first_name},

Thank you for your interest in {role_title} with {org_name}, and for the time you put into your application. After careful consideration, we won't be progressing your application any further on this occasion.

We appreciate you applying and wish you all the best with your search.
{org_name}";

// --- Business days ------------------------------------------------------------------------

/// Weekdays elapsed after `from` up to and including `to`, by calendar date in Sydney time, so a
/// Friday submission is one business day old on Monday. Weekends never count. Australian public
/// holidays are out of scope for now, so a deadline spanning one can arrive a day early...
pub fn business_days_between(from: Timestamp, to: Timestamp) -> i64 {
    business_days(local_date(from), local_date(to))
}

pub fn business_days(from: civil::Date, to: civil::Date) -> i64 {
    if to <= from {
        return 0;
    }
    let total = from.duration_until(to).as_hours() / 24;
    let start = i64::from(from.weekday().to_monday_zero_offset());
    let partial = (1..=total % 7).filter(|day| (start + day) % 7 < 5).count() as i64;
    total / 7 * 5 + partial
}

fn local_date(at: Timestamp) -> civil::Date {
    match at.in_tz(TIMEZONE) {
        Ok(zoned) => zoned.date(),
        Err(_) => at.to_zoned_datetime(tz::TimeZone::UTC).date(),
    }
}

fn now() -> Timestamp {
    laravel::now().into()
}

// --- Settings -----------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub enabled: bool,
    pub candidate_deadline_days: i32,
    pub reviewer_deadline_days: i32,
    pub in_progress_template: String,
    pub not_progressing_template: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            candidate_deadline_days: DEFAULT_CANDIDATE_DEADLINE_DAYS,
            reviewer_deadline_days: DEFAULT_REVIEWER_DEADLINE_DAYS,
            in_progress_template: DEFAULT_IN_PROGRESS_TEMPLATE.into(),
            not_progressing_template: DEFAULT_NOT_PROGRESSING_TEMPLATE.into(),
        }
    }
}

/// An organisation's settings. No row means one created after the guarantee shipped: defaults.
pub async fn settings(org_id: Uuid) -> laravel::Result<Settings> {
    let Some(row) = CourtesySettings::find(org_id).await? else {
        return Ok(Settings::default());
    };
    Ok(Settings {
        enabled: row.enabled,
        candidate_deadline_days: row.candidate_deadline_days,
        reviewer_deadline_days: row.reviewer_deadline_days,
        in_progress_template: row
            .in_progress_template
            .unwrap_or_else(|| DEFAULT_IN_PROGRESS_TEMPLATE.into()),
        not_progressing_template: row
            .not_progressing_template
            .unwrap_or_else(|| DEFAULT_NOT_PROGRESSING_TEMPLATE.into()),
    })
}

/// Organisations that predate the guarantee keep it off until an owner or admin opts in, so
/// nobody suddenly receives email. The migration that shipped the guarantee runs this once; keep
/// it as it is, since changing it would change what that migration did...
pub async fn keep_off_for_existing_organisations(tx: &mut db::AnyTransaction<'_>) -> laravel::Result<()> {
    db::query!(
        tx,
        "INSERT INTO courtesy_settings (org_id, enabled) SELECT id, false FROM organisations ON CONFLICT (org_id) DO NOTHING"
    )
    .insert()
    .await?;
    Ok(())
}

pub struct SettingsInput {
    pub enabled: bool,
    pub candidate_deadline_days: i32,
    pub reviewer_deadline_days: i32,
    pub in_progress_template: Option<String>,
    pub not_progressing_template: Option<String>,
}

/// Owners and admins only. A blank template, or one matching the default, stores as the default
/// so later wording improvements reach organisations that never customised it.
pub async fn update_settings(ctx: &OrgContext, input: SettingsInput) -> laravel::Result<()> {
    if !ctx.can(Permission::UsersManage) {
        return Err(Denied::PermissionDenied.into());
    }
    if !(1..=60).contains(&input.candidate_deadline_days) {
        return Err(laravel::abort_with(
            422,
            "The candidate deadline must be 1 to 60 business days.",
        ));
    }
    if !(1..=30).contains(&input.reviewer_deadline_days) {
        return Err(laravel::abort_with(
            422,
            "The reviewer deadline must be 1 to 30 business days.",
        ));
    }
    let custom = |template: Option<String>, default: &str| {
        template
            .map(|t| t.trim().replace("\r\n", "\n"))
            .filter(|t| !t.is_empty() && t != default)
    };
    let in_progress = custom(input.in_progress_template, DEFAULT_IN_PROGRESS_TEMPLATE);
    let not_progressing = custom(input.not_progressing_template, DEFAULT_NOT_PROGRESSING_TEMPLATE);

    let (org, by, at) = (ctx.org_id, &ctx.user_id, now());
    let (enabled, candidate, reviewer) = (
        input.enabled,
        input.candidate_deadline_days,
        input.reviewer_deadline_days,
    );
    db::query!(
        "INSERT INTO courtesy_settings (org_id, enabled, candidate_deadline_days, reviewer_deadline_days, in_progress_template,
           not_progressing_template, updated_by, updated_at)
         VALUES ({org}, {enabled}, {candidate}, {reviewer}, {in_progress}, {not_progressing}, {by}, {at})
         ON CONFLICT (org_id) DO UPDATE SET enabled = EXCLUDED.enabled, candidate_deadline_days = EXCLUDED.candidate_deadline_days,
           reviewer_deadline_days = EXCLUDED.reviewer_deadline_days, in_progress_template = EXCLUDED.in_progress_template,
           not_progressing_template = EXCLUDED.not_progressing_template, updated_by = EXCLUDED.updated_by, updated_at = EXCLUDED.updated_at"
    )
    .insert()
    .await?;

    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            "courtesy.settings_updated",
            "organisation",
            Some(&org.to_string()),
        )
        .org(org)
        .meta(&RequestMeta::current()),
    )
    .await
}

/// Fills `{first_name}`, `{role_title}` and `{org_name}` in one pass, so a value that happens to
/// contain a placeholder is never expanded.
pub fn render(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 1..];
        match values
            .iter()
            .find(|(key, _)| tail.starts_with(key) && tail[key.len()..].starts_with('}'))
        {
            Some((key, value)) => {
                out.push_str(value);
                rest = &tail[key.len() + 1..];
            }
            None => {
                out.push('{');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

// --- Stage changes ------------------------------------------------------------------------

/// Reacts to a recruiter's stage change. Moving to "not progressing" schedules the close-out,
/// immediately or after a 24-hour hold; moving anywhere else cancels a held one, which is the undo.
pub async fn stage_changed(
    ctx: &OrgContext,
    submission: &Submission,
    new_status: &str,
    hold: bool,
) -> laravel::Result<()> {
    let id = submission.id;
    if new_status != "declined" {
        let cancelled = db::query!(
            "UPDATE courtesy_messages SET status = 'cancelled'
             WHERE submission_id = {id} AND kind = 'not_progressing' AND status = 'scheduled'"
        )
        .update()
        .await?;
        if cancelled > 0 {
            audit_org(ctx, "courtesy.not_progressing_cancelled", id).await?;
        }
        return Ok(());
    }
    if submission.status == SubmissionStatus::Declined || !settings(ctx.org_id).await?.enabled {
        return Ok(());
    }
    let already_told = db::query!(
        "SELECT 1 FROM courtesy_messages WHERE submission_id = {id} AND kind = 'not_progressing' AND status IN ('scheduled', 'sent')"
    )
    .select_one()
    .await?
    .is_some();
    if already_told {
        return Ok(());
    }

    db::query!("UPDATE courtesy_messages SET status = 'cancelled' WHERE submission_id = {id} AND kind = 'in_progress' AND status = 'scheduled'")
        .update()
        .await?;
    let at = now();
    let send_after = if hold { at.checked_add(HOLD).unwrap_or(at) } else { at };
    let Some(message_id) = schedule(ctx.org_id, id, "not_progressing", None, send_after, Some(&ctx.user_id)).await?
    else {
        return Ok(());
    };

    if hold {
        audit_org(ctx, "courtesy.not_progressing_held", id).await
    } else {
        SendCourtesyMessage { message_id }.dispatch().await?;
        Ok(())
    }
}

async fn schedule(
    org_id: Uuid,
    submission_id: Uuid,
    kind: &str,
    reviewer_user_id: Option<&str>,
    send_after: Timestamp,
    created_by: Option<&str>,
) -> laravel::Result<Option<Uuid>> {
    // The partial unique index keeps one scheduled message per kind, so concurrent runs can't double up...
    let at = now();
    db::query!(
        "INSERT INTO courtesy_messages (org_id, submission_id, kind, reviewer_user_id, send_after, created_by, created_at)
         VALUES ({org_id}, {submission_id}, {kind}, {reviewer_user_id}, {send_after}, {created_by}, {at})
         ON CONFLICT DO NOTHING RETURNING id"
    )
    .scalar()
    .await
}

async fn audit_org(ctx: &OrgContext, action: &str, submission_id: Uuid) -> laravel::Result<()> {
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            action,
            "submission",
            Some(&submission_id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

// --- Finding what is due ------------------------------------------------------------------

/// Schedules a "still in progress" update for each stalled application and a nudge for each
/// overdue reviewer, across every organisation with the guarantee on. Returns how many it added.
pub async fn schedule_due_updates() -> laravel::Result<usize> {
    let at = now();
    let mut scheduled = 0;

    // One update per stall, and never two within the deadline: a stall restarts at the latest
    // stage change or edit, and the deadline also counts from the last update sent...
    let stalled = db::query!(
        "SELECT s.id, r.org_id, COALESCE(c.candidate_deadline_days, {DEFAULT_CANDIDATE_DEADLINE_DAYS}) AS deadline,
                GREATEST(s.updated_at, COALESCE(s.submitted_at, s.created_at)) AS last_activity,
                (SELECT max(COALESCE(m.sent_at, m.created_at)) FROM courtesy_messages m
                  WHERE m.submission_id = s.id AND m.kind = 'in_progress' AND m.status IN ('sent', 'suppressed')) AS last_update
         FROM submissions s JOIN requests r ON r.id = s.request_id LEFT JOIN courtesy_settings c ON c.org_id = r.org_id
         WHERE COALESCE(c.enabled, true) AND s.purged_at IS NULL AND r.status <> 'archived'
           AND s.status IN ('received', 'under_review', 'shortlisted', 'interview')"
    )
    .select()
    .await?;
    for row in &stalled {
        let deadline = i64::from(row.try_get::<i32>("deadline")?);
        let last_activity: Timestamp = row.try_get("last_activity")?;
        let last_update: Option<Timestamp> = row.try_get("last_update")?;
        let due = business_days_between(last_activity, at) >= deadline
            && last_update.is_none_or(|sent| sent < last_activity && business_days_between(sent, at) >= deadline);
        if !due {
            continue;
        }
        if schedule(
            row.try_get("org_id")?,
            row.try_get("id")?,
            "in_progress",
            None,
            at,
            None,
        )
        .await?
        .is_some()
        {
            scheduled += 1;
        }
    }

    for waiting in waiting_reviewers(None).await? {
        let anchor = waiting.last_nudge_at.unwrap_or(waiting.shared_at);
        let due = waiting.enabled
            && waiting.nudges_sent < MAX_REVIEWER_NUDGES
            && business_days_between(anchor, at) >= i64::from(waiting.deadline_days);
        if due
            && schedule(
                waiting.org_id,
                waiting.submission_id,
                "reviewer_nudge",
                Some(&waiting.reviewer_user_id),
                at,
                None,
            )
            .await?
            .is_some()
        {
            scheduled += 1;
        }
    }
    Ok(scheduled)
}

/// Scheduled messages whose time has come, including held close-outs.
pub async fn due_message_ids() -> laravel::Result<Vec<Uuid>> {
    let at = now();
    db::query!("SELECT id FROM courtesy_messages WHERE status = 'scheduled' AND send_after <= {at} ORDER BY send_after")
        .select()
        .await?
        .iter()
        .map(|r| r.try_get("id"))
        .collect()
}

// --- Sending ------------------------------------------------------------------------------

/// Sends one scheduled message if it still applies. The row is claimed before sending and put
/// back if the provider fails, so a retry never sends twice and a failure is never logged as sent.
pub async fn deliver(message_id: Uuid) -> laravel::Result<()> {
    let Some(message) = CourtesyMessage::find(message_id).await? else {
        return Ok(());
    };
    if message.status != CourtesyStatus::Scheduled || message.send_after > now() {
        return Ok(());
    }
    let Some(email) = compose(&message).await? else {
        return finish(&message, "cancelled").await;
    };

    if mail::is_suppressed(&email.to).await? {
        finish(&message, "suppressed").await?;
        return audit_system(&message, "courtesy.message_suppressed").await;
    }
    let at = now();
    let id = message.id;
    let claimed = db::query!(
        "UPDATE courtesy_messages SET status = 'sent', sent_at = {at} WHERE id = {id} AND status = 'scheduled'"
    )
    .update()
    .await?;
    if claimed == 0 {
        return Ok(());
    }
    if let Err(error) = mail::send(email).await {
        db::query!("UPDATE courtesy_messages SET status = 'scheduled', sent_at = NULL WHERE id = {id}")
            .update()
            .await?;
        return Err(error);
    }

    let action = match message.kind {
        CourtesyKind::InProgress => "courtesy.in_progress_sent",
        CourtesyKind::NotProgressing => "courtesy.not_progressing_sent",
        CourtesyKind::ReviewerNudge => "courtesy.reviewer_nudge_sent",
    };
    audit_system(&message, action).await
}

async fn finish(message: &CourtesyMessage, status: &str) -> laravel::Result<()> {
    let id = message.id;
    db::query!("UPDATE courtesy_messages SET status = {status} WHERE id = {id} AND status = 'scheduled'")
        .update()
        .await?;
    Ok(())
}

async fn audit_system(message: &CourtesyMessage, action: &str) -> laravel::Result<()> {
    audit::record(
        Entry::new(
            ActorType::System,
            None,
            action,
            "submission",
            Some(&message.submission_id.to_string()),
        )
        .org(message.org_id),
    )
    .await
}

/// The email for a message that still applies, or `None` when the application moved on, the
/// guarantee was switched off, or there is nobody to send to.
async fn compose(message: &CourtesyMessage) -> laravel::Result<Option<Email>> {
    use SubmissionStatus::*;

    let Some(submission) = Submission::find(message.submission_id).await? else {
        return Ok(None);
    };
    let Some(request) = JobRequest::find(submission.request_id)
        .await?
        .filter(|r| r.org_id == message.org_id)
    else {
        return Ok(None);
    };
    let Some(org) = Organisation::find(request.org_id).await? else {
        return Ok(None);
    };
    let settings = settings(org.id).await?;
    if !settings.enabled || submission.purged_at.is_some() {
        return Ok(None);
    }
    let sender = OrgSender::of(&org);

    match message.kind {
        CourtesyKind::InProgress
            if matches!(submission.status, Received | UnderReview | Shortlisted | Interview)
                && submission.updated_at <= message.created_at =>
        {
            candidate_email(
                &submission,
                &request,
                &sender,
                &settings.in_progress_template,
                "An update on your application",
            )
            .await
        }
        CourtesyKind::NotProgressing if submission.status == Declined => {
            candidate_email(
                &submission,
                &request,
                &sender,
                &settings.not_progressing_template,
                "Your application",
            )
            .await
        }
        CourtesyKind::ReviewerNudge => reviewer_nudge(message, &submission, &request, &sender).await,
        _ => Ok(None),
    }
}

async fn candidate_email(
    submission: &Submission,
    request: &JobRequest,
    org: &OrgSender,
    template: &str,
    heading: &str,
) -> laravel::Result<Option<Email>> {
    let mut first_name = "there".to_owned();
    let mut to = submission.responder_email.clone();
    if let Some(account) = submission.candidate_account_id {
        let row = db::query!(
            "SELECT u.email, u.name, u.erased_at IS NOT NULL AS erased FROM candidate_accounts c JOIN \"user\" u ON u.id = c.user_id
             WHERE c.id = {account}"
        )
        .select_one()
        .await?;
        if let Some(row) = row {
            if row.try_get::<bool>("erased")? {
                return Ok(None);
            }
            to = Some(row.try_get("email")?);
            let name: String = row.try_get("name")?;
            if let Some(first) = name.split_whitespace().next() {
                first_name = first.to_owned();
            }
        }
    }
    let Some(to) = to.filter(|t| !t.trim().is_empty()) else {
        return Ok(None);
    };

    let text = render(
        template,
        &[
            ("first_name", &first_name),
            ("role_title", &request.title),
            ("org_name", &org.org_name),
        ],
    );
    Ok(Some(Email {
        to,
        from: Some(from_address(Some(org))),
        subject: format!("{heading} — {}", request.title),
        heading: heading.into(),
        body: text_to_html(&text),
        footer_note: Some(format!(
            "{} sent this through Recruvault so you are never left without an answer. Sign in to Recruvault to see your applications.",
            escape(&org.org_name)
        )),
        ..Email::default()
    }))
}

/// Escapes only what HTML needs, so apostrophes in the wording survive into the plain-text part...
fn text_to_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\n', "<br>\n")
}

async fn reviewer_nudge(
    message: &CourtesyMessage,
    submission: &Submission,
    request: &JobRequest,
    org: &OrgSender,
) -> laravel::Result<Option<Email>> {
    use SubmissionStatus::*;

    if !matches!(
        submission.status,
        Received | UnderReview | Shortlisted | Interview | Offer | Accepted | FollowUp
    ) {
        return Ok(None);
    }
    let (Some(reviewer), id) = (message.reviewer_user_id.as_deref(), submission.id) else {
        return Ok(None);
    };
    let Some(row) = db::query!(
        "SELECT u.email, sh.created_at FROM submission_shares sh JOIN \"user\" u ON u.id = sh.user_id
         WHERE sh.submission_id = {id} AND sh.user_id = {reviewer} AND sh.first_viewed_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM reviewer_feedback f WHERE f.submission_id = sh.submission_id AND f.user_id = sh.user_id)"
    )
    .select_one()
    .await?
    else {
        return Ok(None);
    };
    let shared_at: Timestamp = row.try_get("created_at")?;
    let title = escape(&request.title);

    Ok(Some(Email {
        to: row.try_get("email")?,
        from: Some(from_address(Some(org))),
        subject: format!(
            "Reminder: an application is waiting for your review — {}",
            request.title
        ),
        heading: "An application is waiting for your review".into(),
        body: format!(
            "An application for <strong>{title}</strong> was shared with you on {}. The candidate is waiting to hear back, so please open it and record whether you recommend progressing them.",
            mail::date_string(shared_at)
        ),
        cta_label: Some("Review application".into()),
        cta_url: Some(app_url(&format!("/dashboard/requests/{}/submissions/{id}", request.id))),
        ..Email::default()
    }))
}

// --- What the recruiter sees --------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwedCandidate {
    pub submission_id: Uuid,
    pub request_id: Uuid,
    pub role_title: String,
    pub status: String,
    pub last_update_at: Timestamp,
    pub business_days_waiting: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingReviewer {
    pub submission_id: Uuid,
    pub request_id: Uuid,
    pub role_title: String,
    pub reviewer_user_id: String,
    pub reviewer_name: String,
    pub shared_at: Timestamp,
    pub business_days_waiting: i64,
    pub overdue: bool,
    pub nudges_sent: i32,
    #[serde(skip)]
    pub org_id: Uuid,
    #[serde(skip)]
    pub enabled: bool,
    #[serde(skip)]
    pub deadline_days: i32,
    #[serde(skip)]
    pub last_nudge_at: Option<Timestamp>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub guarantee_enabled: bool,
    pub candidate_deadline_days: i32,
    pub reviewer_deadline_days: i32,
    pub owed: Vec<OwedCandidate>,
    pub waiting: Vec<WaitingReviewer>,
}

/// Candidates owed a response and reviewers holding things up, over the caller's roles (all
/// roles for org-wide roles), as on the dashboard.
pub async fn overview(ctx: &OrgContext) -> laravel::Result<Overview> {
    let settings = settings(ctx.org_id).await?;
    let (org, me, all) = (ctx.org_id, &ctx.user_id, ctx.can(Permission::SubmissionsViewAll));
    let at = now();

    let rows = db::query!(
        "SELECT s.id, s.request_id, r.title, s.status, GREATEST(s.updated_at, COALESCE(s.submitted_at, s.created_at)) AS last_update_at,
                EXISTS (SELECT 1 FROM courtesy_messages m WHERE m.submission_id = s.id AND m.kind = 'in_progress' AND m.status = 'sent'
                          AND m.sent_at >= GREATEST(s.updated_at, COALESCE(s.submitted_at, s.created_at))) AS updated
         FROM submissions s JOIN requests r ON r.id = s.request_id
         WHERE r.org_id = {org} AND ({all} OR r.created_by = {me}) AND s.purged_at IS NULL
           AND s.status IN ('received', 'under_review', 'shortlisted', 'interview')
         ORDER BY last_update_at, s.id"
    )
    .select()
    .await?;
    let mut owed = Vec::new();
    for row in &rows {
        let last_update_at: Timestamp = row.try_get("last_update_at")?;
        let waiting = business_days_between(last_update_at, at);
        let updated = settings.enabled && row.try_get::<bool>("updated")?;
        if waiting >= i64::from(settings.candidate_deadline_days) && !updated {
            owed.push(OwedCandidate {
                submission_id: row.try_get("id")?,
                request_id: row.try_get("request_id")?,
                role_title: row.try_get("title")?,
                status: row.try_get("status")?,
                last_update_at,
                business_days_waiting: waiting,
            });
        }
    }

    let waiting = waiting_reviewers(Some((ctx, all))).await?;
    Ok(Overview {
        guarantee_enabled: settings.enabled,
        candidate_deadline_days: settings.candidate_deadline_days,
        reviewer_deadline_days: settings.reviewer_deadline_days,
        owed,
        waiting,
    })
}

/// Shares not yet opened or answered on live applications, oldest first. `None` covers every
/// organisation, for the scheduled run.
async fn waiting_reviewers(scope: Option<(&OrgContext, bool)>) -> laravel::Result<Vec<WaitingReviewer>> {
    let org: Option<Uuid> = scope.map(|(ctx, _)| ctx.org_id);
    let me: Option<&str> = scope.map(|(ctx, _)| ctx.user_id.as_str());
    let all = scope.is_none_or(|(_, all)| all);
    let rows = db::query!(
        "SELECT sh.submission_id, sh.user_id, sh.created_at AS shared_at, u.name, s.request_id, r.title, r.org_id,
                COALESCE(c.enabled, true) AS enabled, COALESCE(c.reviewer_deadline_days, {DEFAULT_REVIEWER_DEADLINE_DAYS}) AS deadline,
                (SELECT count(*) FROM courtesy_messages m WHERE m.submission_id = sh.submission_id AND m.kind = 'reviewer_nudge'
                   AND m.reviewer_user_id = sh.user_id AND m.status IN ('sent', 'suppressed'))::int AS nudges,
                (SELECT max(COALESCE(m.sent_at, m.created_at)) FROM courtesy_messages m WHERE m.submission_id = sh.submission_id
                   AND m.kind = 'reviewer_nudge' AND m.reviewer_user_id = sh.user_id AND m.status IN ('sent', 'suppressed')) AS last_nudge_at
         FROM submission_shares sh JOIN submissions s ON s.id = sh.submission_id JOIN requests r ON r.id = s.request_id
         JOIN \"user\" u ON u.id = sh.user_id LEFT JOIN courtesy_settings c ON c.org_id = r.org_id
         WHERE sh.first_viewed_at IS NULL AND s.purged_at IS NULL
           AND s.status IN ('received', 'under_review', 'shortlisted', 'interview', 'offer', 'accepted', 'follow_up')
           AND NOT EXISTS (SELECT 1 FROM reviewer_feedback f WHERE f.submission_id = sh.submission_id AND f.user_id = sh.user_id)
           AND ({org}::uuid IS NULL OR r.org_id = {org}) AND ({all} OR r.created_by = {me})
         ORDER BY sh.created_at, sh.id"
    )
    .select()
    .await?;

    let at = now();
    rows.iter()
        .map(|row| {
            let shared_at: Timestamp = row.try_get("shared_at")?;
            let deadline_days: i32 = row.try_get("deadline")?;
            let business_days_waiting = business_days_between(shared_at, at);
            Ok(WaitingReviewer {
                submission_id: row.try_get("submission_id")?,
                request_id: row.try_get("request_id")?,
                role_title: row.try_get("title")?,
                reviewer_user_id: row.try_get("user_id")?,
                reviewer_name: row.try_get("name")?,
                shared_at,
                business_days_waiting,
                overdue: business_days_waiting >= i64::from(deadline_days),
                nudges_sent: row.try_get("nudges")?,
                org_id: row.try_get("org_id")?,
                enabled: row.try_get("enabled")?,
                deadline_days,
                last_nudge_at: row.try_get("last_nudge_at")?,
            })
        })
        .collect()
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub kind: CourtesyKind,
    pub status: CourtesyStatus,
    pub reviewer_name: Option<String>,
    pub send_after: Timestamp,
    pub sent_at: Option<Timestamp>,
}

/// One submission's courtesy messages, newest first. The caller has already passed the
/// submission's access gate.
pub async fn log_for(submission_id: Uuid) -> laravel::Result<Vec<LogEntry>> {
    let names: HashMap<String, String> = db::query!(
        "SELECT u.id, u.name FROM courtesy_messages m JOIN \"user\" u ON u.id = m.reviewer_user_id WHERE m.submission_id = {submission_id}"
    )
    .select()
    .await?
    .iter()
    .map(|r| Ok((r.try_get("id")?, r.try_get("name")?)))
    .collect::<laravel::Result<_>>()?;

    Ok(CourtesyMessage::query()
        .filter(CourtesyMessage::submission_id.eq(submission_id))
        .order_by(CourtesyMessage::created_at.desc())
        .get()
        .await?
        .into_iter()
        .map(|m| LogEntry {
            kind: m.kind,
            status: m.status,
            reviewer_name: m.reviewer_user_id.and_then(|id| names.get(&id).cloned()),
            send_after: m.send_after,
            sent_at: m.sent_at,
        })
        .collect())
}

/// The reviewer opened the shared application, which counts as a response.
pub async fn mark_viewed(submission_id: Uuid, user_id: &str) -> laravel::Result<()> {
    let at = now();
    db::query!(
        "UPDATE submission_shares SET first_viewed_at = {at}
         WHERE submission_id = {submission_id} AND user_id = {user_id} AND first_viewed_at IS NULL"
    )
    .update()
    .await?;
    Ok(())
}

// --- Reviewer feedback --------------------------------------------------------------------

/// A reviewer's recommendation on an application shared with them. Only the reviewers it was
/// shared with may respond; the note is encrypted under the organisation's key.
pub async fn record_feedback(
    ctx: &OrgContext,
    vault: &UnlockedVault,
    submission_id: Uuid,
    recommendation: Recommendation,
    note: Option<&str>,
) -> laravel::Result<()> {
    let (submission, _) = assert_submission_access(ctx, submission_id).await?;
    let me = &ctx.user_id;
    let shared = db::query!("SELECT 1 FROM submission_shares WHERE submission_id = {submission_id} AND user_id = {me}")
        .select_one()
        .await?
        .is_some();
    if !shared {
        return Err(laravel::abort_with(
            403,
            "Only reviewers this application was shared with can respond.",
        ));
    }
    if submission.purged_at.is_some() {
        return Err(laravel::abort_with(409, "This application has been deleted."));
    }

    let note = note.map(str::trim).filter(|n| !n.is_empty());
    let (note_encrypted, dek_id) = match note {
        Some(note) => {
            let (encrypted, dek_id) = keys::encrypt_field(
                note,
                &WrapSpec::Crk {
                    crk: vault.crk.clone(),
                    owner_type: "organisation".into(),
                    owner_id: ctx.org_id,
                    purpose: "reviewer_feedback".into(),
                    key_version: vault.vault_version,
                },
            )
            .await?;
            (Some(encrypted), Some(dek_id))
        }
        None => (None, None),
    };
    let previous: Option<Uuid> = db::query!(
        "SELECT dek_id FROM reviewer_feedback WHERE submission_id = {submission_id} AND user_id = {me} AND dek_id IS NOT NULL"
    )
    .scalar()
    .await?;

    let (org, at) = (ctx.org_id, now());
    let recommendation = match recommendation {
        Recommendation::Recommend => "recommend",
        Recommendation::DoNotRecommend => "do_not_recommend",
    };
    db::query!(
        "INSERT INTO reviewer_feedback (org_id, submission_id, user_id, recommendation, note_encrypted, dek_id)
         VALUES ({org}, {submission_id}, {me}, {recommendation}, {note_encrypted}, {dek_id})
         ON CONFLICT (submission_id, user_id) DO UPDATE SET recommendation = EXCLUDED.recommendation,
           note_encrypted = EXCLUDED.note_encrypted, dek_id = EXCLUDED.dek_id, updated_at = {at}"
    )
    .insert()
    .await?;
    if let Some(dek_id) = previous {
        keys::shred_data_key(dek_id).await?;
    }

    audit_org(ctx, "submission.reviewer_feedback_recorded", submission_id).await
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Feedback {
    pub user_id: String,
    pub reviewer_name: String,
    pub recommendation: Recommendation,
    pub note: Option<String>,
    pub updated_at: Timestamp,
}

/// Feedback on one application. Reviewers see only their own; everyone else who can open the
/// application sees all of it.
pub async fn feedback_for(ctx: &OrgContext, submission_id: Uuid, crk: &[u8]) -> laravel::Result<Vec<Feedback>> {
    let (org, me, own_only) = (ctx.org_id, &ctx.user_id, !ctx.can(Permission::SubmissionsViewOwn));
    let rows = db::query!(
        "SELECT f.user_id, u.name, f.recommendation, f.note_encrypted, f.dek_id, f.updated_at
         FROM reviewer_feedback f JOIN \"user\" u ON u.id = f.user_id
         WHERE f.submission_id = {submission_id} AND f.org_id = {org} AND (NOT {own_only} OR f.user_id = {me})
         ORDER BY f.updated_at DESC"
    )
    .select()
    .await?;

    let material = KeyMaterial::crk(crk.to_vec());
    let mut feedback = Vec::new();
    for row in &rows {
        let note = match (
            row.try_get::<Option<String>>("note_encrypted")?,
            row.try_get::<Option<Uuid>>("dek_id")?,
        ) {
            (Some(encrypted), Some(dek_id)) => Some(keys::decrypt_field(&encrypted, dek_id, &material).await?),
            _ => None,
        };
        let recommendation = match row.try_get::<String>("recommendation")?.as_str() {
            "recommend" => Recommendation::Recommend,
            _ => Recommendation::DoNotRecommend,
        };
        feedback.push(Feedback {
            user_id: row.try_get("user_id")?,
            reviewer_name: row.try_get("name")?,
            recommendation,
            note,
            updated_at: row.try_get("updated_at")?,
        });
    }
    Ok(feedback)
}

/// Purging an application crypto-shreds reviewers' notes with it; recommendations stay as
/// metadata.
pub async fn shred_feedback(submission_id: Uuid) -> laravel::Result<()> {
    let dek_ids: Vec<Uuid> =
        db::query!("SELECT dek_id FROM reviewer_feedback WHERE submission_id = {submission_id} AND dek_id IS NOT NULL")
            .select()
            .await?
            .iter()
            .map(|r| r.try_get("dek_id"))
            .collect::<laravel::Result<_>>()?;
    for dek_id in dek_ids {
        keys::shred_data_key(dek_id).await?;
    }
    db::query!(
        "UPDATE reviewer_feedback SET note_encrypted = NULL, dek_id = NULL WHERE submission_id = {submission_id}"
    )
    .update()
    .await?;
    Ok(())
}
