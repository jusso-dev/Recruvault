//! Contractor timesheets for placed submissions: capture and approval only, never pay.
//!
//! A recruiter enables timesheets on a placed submission and names the client approver. The
//! contractor records each weekly period and submits it; the approver gets an opaque link that
//! works for one decision and expires after 14 days. A query sends it back for changes, and a
//! resubmission kills the old link. Approved revisions are locked; a correction is a new revision
//! that needs approval again.
//!
//! The approver's details, the contractor's notes and the approver's comments are sealed under one
//! data key per setup. That key is wrapped with the deployment key, not a customer key, because
//! reminders go out unattended and must read the approver's address. Purging the submission
//! shreds it.

use std::collections::BTreeMap;

use laravel::db::{self, Json};
use laravel::str::Uuid;
use laravel::time::civil::{Date, Weekday};
use laravel::time::{SignedDuration, Timestamp, ToSpan};
use serde::Serialize;
use serde_json::{Value, json};

use crate::access::guards::{CandidateContext, OrgContext};
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::crypto::keys::{self, KeyMaterial, WrapSpec, sha256_hex};
use crate::domain::links::Closed;
use crate::domain::review::{assert_submission_access, can_manage_request};
use crate::domain::tokens::timesheet_approval_token;
use crate::http::RequestMeta;
use crate::models::{
    ActorType, SubmissionStatus, Timesheet, TimesheetApproval, TimesheetEntry, TimesheetSetup, TimesheetStatus,
    TimesheetUnit,
};

/// Periods follow the agency's local calendar.
pub const ZONE: &str = "Australia/Sydney";
pub const LINK_TTL: SignedDuration = SignedDuration::from_hours(14 * 24);
/// Approver reminders go out this many days after the link was issued; after the last one the
/// recruiter's board flags the timesheet.
pub const APPROVER_REMINDER_DAYS: [i64; 2] = [2, 4];
/// Days after a period ends that the contractor gets the overdue reminder.
pub const OVERDUE_REMINDER_DAYS: i64 = 2;
/// How far back the board looks for missing periods.
const MISSING_LOOKBACK_PERIODS: i64 = 8;
const MAX_NOTE: usize = 500;
const MAX_COMMENT: usize = 2000;

fn now() -> Timestamp {
    laravel::now().into()
}

fn bad(message: impl Into<String>) -> laravel::Error {
    laravel::abort_with(422, message.into())
}

fn conflict(message: &str) -> laravel::Error {
    laravel::abort_with(409, message)
}

fn not_found() -> laravel::Error {
    laravel::abort_with(404, "Timesheet not found.")
}

fn days(n: i64) -> SignedDuration {
    SignedDuration::from_hours(24 * n)
}

// --- Periods ------------------------------------------------------------------------------

pub fn today() -> Date {
    laravel::now()
        .in_tz(ZONE)
        .map(|zoned| zoned.date())
        .unwrap_or_else(|_| laravel::time::today())
}

pub fn shift(date: Date, n: i64) -> Date {
    date.checked_add(n.days()).unwrap_or(date)
}

/// The last day of the weekly period holding `date`. `end_weekday` is ISO: 1 Monday, 7 Sunday.
pub fn period_end_for(date: Date, end_weekday: i32) -> Date {
    let end = Weekday::from_monday_one_offset(end_weekday.clamp(1, 7) as i8).unwrap_or(Weekday::Sunday);
    shift(date, i64::from(date.weekday().until(end)))
}

pub fn period_start(end: Date) -> Date {
    shift(end, -6)
}

pub fn period_dates(end: Date) -> Vec<Date> {
    (0..7).map(|offset| shift(period_start(end), offset)).collect()
}

pub fn period_label(end: Date) -> String {
    format!(
        "{} – {}",
        period_start(end).strftime("%a %-d %b"),
        end.strftime("%a %-d %b %Y")
    )
}

pub fn format_quantity(quantity: f64, unit: TimesheetUnit) -> String {
    let number = format!("{quantity:.2}");
    let number = number.trim_end_matches('0').trim_end_matches('.');
    format!("{number} {}", unit.label())
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// The setup's first period end through the period holding today, oldest first.
pub fn open_periods(setup: &TimesheetSetup, today: Date) -> Vec<Date> {
    let (first, last) = (
        period_end_for(setup.starts_on, setup.period_end_weekday),
        period_end_for(today, setup.period_end_weekday),
    );
    let mut ends = Vec::new();
    let mut end = first;
    while end <= last {
        ends.push(end);
        end = shift(end, 7);
    }
    ends
}

fn check_period(setup: &TimesheetSetup, end: Date) -> laravel::Result<()> {
    if !open_periods(setup, today()).contains(&end) {
        return Err(bad("That is not an open timesheet period."));
    }
    Ok(())
}

// --- Sealed fields -------------------------------------------------------------------------

async fn setup_key(setup: &TimesheetSetup) -> laravel::Result<Vec<u8>> {
    keys::data_key(setup.dek_id, &KeyMaterial::default()).await
}

pub struct Approver {
    pub name: String,
    pub email: String,
}

pub async fn approver(setup: &TimesheetSetup) -> laravel::Result<Approver> {
    let key = setup_key(setup).await?;
    Ok(Approver {
        name: keys::decrypt_field_with_key(&setup.approver_name_encrypted, &key)?,
        email: keys::decrypt_field_with_key(&setup.approver_email_encrypted, &key)?,
    })
}

pub async fn notes(setup: &TimesheetSetup, timesheet: &Timesheet) -> laravel::Result<BTreeMap<Date, String>> {
    let Some(sealed) = &timesheet.notes_encrypted else {
        return Ok(BTreeMap::new());
    };
    let plain = keys::decrypt_field_with_key(sealed, &setup_key(setup).await?)?;
    Ok(serde_json::from_str(&plain).unwrap_or_default())
}

// --- Loading ------------------------------------------------------------------------------

/// What the timesheet hangs off: the placed submission's role and contractor.
#[derive(Clone, Debug)]
pub struct Placement {
    pub submission_id: Uuid,
    pub request_id: Uuid,
    pub org_id: Uuid,
    pub role_title: String,
    pub created_by: String,
    pub candidate_account_id: Option<Uuid>,
    pub contractor_name: String,
    pub contractor_email: Option<String>,
    pub purged: bool,
}

impl Placement {
    pub fn contractor_first_name(&self) -> String {
        self.contractor_name
            .split_whitespace()
            .next()
            .unwrap_or("The contractor")
            .to_owned()
    }
}

pub async fn placement(submission_id: Uuid) -> laravel::Result<Option<Placement>> {
    let Some(row) = db::query!(
        "SELECT s.id, s.candidate_account_id, s.purged_at IS NOT NULL AS purged, r.id AS request_id, r.org_id,
                r.title, r.created_by, u.name, u.email
         FROM submissions s JOIN requests r ON r.id = s.request_id
         LEFT JOIN candidate_accounts c ON c.id = s.candidate_account_id LEFT JOIN \"user\" u ON u.id = c.user_id
         WHERE s.id = {submission_id}"
    )
    .select_one()
    .await?
    else {
        return Ok(None);
    };
    Ok(Some(Placement {
        submission_id: row.try_get("id")?,
        request_id: row.try_get("request_id")?,
        org_id: row.try_get("org_id")?,
        role_title: row.try_get("title")?,
        created_by: row.try_get("created_by")?,
        candidate_account_id: row.try_get("candidate_account_id")?,
        contractor_name: row.try_get::<Option<String>>("name")?.unwrap_or_default(),
        contractor_email: row.try_get("email")?,
        purged: row.try_get("purged")?,
    }))
}

async fn setup_by_submission(submission_id: Uuid) -> laravel::Result<Option<TimesheetSetup>> {
    TimesheetSetup::query()
        .filter(TimesheetSetup::submission_id.eq(submission_id))
        .first()
        .await
}

pub async fn latest(setup_id: Uuid, end: Date) -> laravel::Result<Option<Timesheet>> {
    Timesheet::query()
        .filter(Timesheet::setup_id.eq(setup_id) & Timesheet::period_end.eq(end))
        .order_by(Timesheet::revision.desc())
        .first()
        .await
}

pub async fn revisions(setup_id: Uuid, end: Date) -> laravel::Result<Vec<Timesheet>> {
    Timesheet::query()
        .filter(Timesheet::setup_id.eq(setup_id) & Timesheet::period_end.eq(end))
        .order_by(Timesheet::revision.desc())
        .get()
        .await
}

// --- Audit --------------------------------------------------------------------------------

async fn audit_org(ctx: &OrgContext, action: &str, target_type: &str, target_id: &str) -> laravel::Result<()> {
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            action,
            target_type,
            Some(target_id),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

async fn audit_candidate(
    ctx: &CandidateContext,
    org_id: Uuid,
    action: &str,
    timesheet_id: Uuid,
) -> laravel::Result<()> {
    let actor = ctx.candidate_account_id.to_string();
    audit::record(
        Entry::new(
            ActorType::Candidate,
            Some(&actor),
            action,
            "timesheet",
            Some(&timesheet_id.to_string()),
        )
        .org(org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

pub async fn audit_system(org_id: Uuid, action: &str, target_type: &str, target_id: &str) -> laravel::Result<()> {
    audit::record(Entry::new(ActorType::System, None, action, target_type, Some(target_id)).org(org_id)).await
}

// --- Recruiter setup ----------------------------------------------------------------------

pub struct SetupInput {
    pub approver_name: String,
    pub approver_email: String,
    pub period_end_weekday: i32,
    pub unit: TimesheetUnit,
    pub expected_quantity: Option<f64>,
    pub starts_on: Option<Date>,
}

/// Owner, admin or the role's recruiter, on a placed submission whose contractor has an account.
async fn managed_placement(ctx: &OrgContext, submission_id: Uuid) -> laravel::Result<Placement> {
    let (submission, request) = assert_submission_access(ctx, submission_id).await?;
    if !ctx.can(Permission::RequestsCreate) || !can_manage_request(ctx, &request.created_by) {
        return Err(laravel::abort_with(404, "Submission not found."));
    }
    if submission.purged_at.is_some() {
        return Err(conflict("This application has been deleted."));
    }
    placement(submission_id).await?.ok_or_else(not_found)
}

/// Enables timesheets on a placed submission, or updates the approver and period settings.
pub async fn enable(ctx: &OrgContext, submission_id: Uuid, input: SetupInput) -> laravel::Result<Uuid> {
    let placement = managed_placement(ctx, submission_id).await?;
    let status: Option<SubmissionStatus> = crate::models::Submission::find(submission_id).await?.map(|s| s.status);
    if status != Some(SubmissionStatus::Placed) {
        return Err(conflict("Timesheets can only be enabled on a placed application."));
    }
    if placement.candidate_account_id.is_none() {
        return Err(conflict(
            "The contractor needs a Recruvault job seeker account linked to this application before they can enter timesheets.",
        ));
    }

    let (name, email) = (input.approver_name.trim(), input.approver_email.trim().to_lowercase());
    if name.is_empty() || !email.contains('@') {
        return Err(bad("Enter the approver's name and email address."));
    }
    if !(1..=7).contains(&input.period_end_weekday) {
        return Err(bad("Choose the weekday the period ends on."));
    }
    if input.expected_quantity.is_some_and(|q| !(0.0..=168.0).contains(&q)) {
        return Err(bad("The expected quantity is out of range."));
    }

    let at = now();
    let (weekday, unit, expected) = (
        input.period_end_weekday,
        input.unit,
        input.expected_quantity.map(round2),
    );
    let existing = setup_by_submission(submission_id).await?;
    let id = match existing {
        Some(setup) => {
            let key = setup_key(&setup).await?;
            let (sealed_name, sealed_email) = (
                keys::encrypt_field_with_key(name, &key)?,
                keys::encrypt_field_with_key(&email, &key)?,
            );
            let (id, starts_on) = (setup.id, input.starts_on.unwrap_or(setup.starts_on));
            db::query!(
                "UPDATE timesheet_setups SET approver_name_encrypted = {sealed_name}, approver_email_encrypted = {sealed_email},
                   period_end_weekday = {weekday}, unit = {unit}, expected_quantity = {expected}, starts_on = {starts_on},
                   updated_at = {at}
                 WHERE id = {id}"
            )
            .update()
            .await?;
            audit_org(ctx, "timesheet.setup_updated", "timesheet_setup", &id.to_string()).await?;
            id
        }
        None => {
            let (dek_id, key) = keys::create_data_key(&WrapSpec::Legacy).await?;
            let (sealed_name, sealed_email) = (
                keys::encrypt_field_with_key(name, &key)?,
                keys::encrypt_field_with_key(&email, &key)?,
            );
            let (org_id, enabled_by, starts_on) = (ctx.org_id, &ctx.user_id, input.starts_on.unwrap_or_else(today));
            let id: Uuid = db::query!(
                "INSERT INTO timesheet_setups (org_id, submission_id, approver_name_encrypted, approver_email_encrypted, dek_id,
                   period_end_weekday, unit, expected_quantity, starts_on, enabled_by)
                 VALUES ({org_id}, {submission_id}, {sealed_name}, {sealed_email}, {dek_id}, {weekday}, {unit}, {expected},
                   {starts_on}, {enabled_by})
                 RETURNING id"
            )
            .scalar()
            .await?
            .expect("inserted setup");
            audit_org(ctx, "timesheet.setup_enabled", "timesheet_setup", &id.to_string()).await?;
            id
        }
    };
    Ok(id)
}

// --- Contractor entry ---------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct DayInput {
    pub date: Date,
    pub quantity: f64,
    pub note: Option<String>,
}

/// The contractor's own setup on a live submission; anything else is a 404.
pub async fn setup_for_candidate(
    ctx: &CandidateContext,
    setup_id: Uuid,
) -> laravel::Result<(TimesheetSetup, Placement)> {
    let setup = TimesheetSetup::find(setup_id).await?.ok_or_else(not_found)?;
    let placement = placement(setup.submission_id)
        .await?
        .filter(|p| p.candidate_account_id == Some(ctx.candidate_account_id) && !p.purged)
        .ok_or_else(not_found)?;
    Ok((setup, placement))
}

fn validate_days(setup: &TimesheetSetup, end: Date, input: &[DayInput]) -> laravel::Result<Vec<DayInput>> {
    let allowed = period_dates(end);
    let max = setup.unit.daily_max();
    let mut seen = Vec::new();
    let mut days = Vec::new();
    for day in input {
        if !allowed.contains(&day.date) {
            return Err(bad(format!("{} is outside this period.", day.date)));
        }
        if seen.contains(&day.date) {
            return Err(bad(format!("{} is entered twice.", day.date)));
        }
        if !day.quantity.is_finite() || day.quantity < 0.0 || day.quantity > max {
            return Err(bad(format!(
                "Enter between 0 and {} {} for {}.",
                max,
                setup.unit.label(),
                day.date
            )));
        }
        let note = day.note.as_deref().map(str::trim).filter(|n| !n.is_empty());
        if note.is_some_and(|n| n.chars().count() > MAX_NOTE) {
            return Err(bad(format!("Notes are limited to {MAX_NOTE} characters.")));
        }
        seen.push(day.date);
        if day.quantity > 0.0 || note.is_some() {
            days.push(DayInput {
                date: day.date,
                quantity: round2(day.quantity),
                note: note.map(str::to_owned),
            });
        }
    }
    days.sort_by_key(|d| d.date);
    Ok(days)
}

/// Saves the period's draft. A submitted or approved revision can't be edited: the contractor
/// waits for the decision, or starts a correction.
pub async fn save_draft(
    ctx: &CandidateContext,
    setup_id: Uuid,
    end: Date,
    input: &[DayInput],
) -> laravel::Result<Timesheet> {
    let (setup, placement) = setup_for_candidate(ctx, setup_id).await?;
    check_period(&setup, end)?;
    let days = validate_days(&setup, end, input)?;

    let entries = Json(
        days.iter()
            .map(|d| TimesheetEntry {
                date: d.date,
                quantity: d.quantity,
            })
            .collect::<Vec<_>>(),
    );
    let total = round2(days.iter().map(|d| d.quantity).sum());
    let notes: BTreeMap<Date, String> = days.iter().filter_map(|d| Some((d.date, d.note.clone()?))).collect();
    let sealed_notes = if notes.is_empty() {
        None
    } else {
        Some(keys::encrypt_field_with_key(
            &serde_json::to_string(&notes)?,
            &setup_key(&setup).await?,
        )?)
    };

    let at = now();
    let current = latest(setup.id, end).await?;
    let id = match current {
        Some(sheet) if matches!(sheet.status, TimesheetStatus::Draft | TimesheetStatus::Queried) => {
            let id = sheet.id;
            db::query!(
                "UPDATE timesheets SET entries = {entries}, notes_encrypted = {sealed_notes}, total = {total}, updated_at = {at}
                 WHERE id = {id} AND status IN ('draft', 'queried')"
            )
            .update()
            .await?;
            id
        }
        Some(sheet) if sheet.status == TimesheetStatus::Approved => {
            return Err(conflict(
                "This timesheet is approved and locked. Start a correction to change it.",
            ));
        }
        Some(_) => return Err(conflict("This timesheet is waiting for approval and can't be changed.")),
        None => {
            let (org_id, start) = (setup.org_id, period_start(end));
            let id: Uuid = db::query!(
                "INSERT INTO timesheets (setup_id, org_id, period_start, period_end, entries, notes_encrypted, total)
                 VALUES ({setup_id}, {org_id}, {start}, {end}, {entries}, {sealed_notes}, {total})
                 ON CONFLICT (setup_id, period_end, revision) DO NOTHING
                 RETURNING id"
            )
            .scalar()
            .await?
            .ok_or_else(|| conflict("This timesheet changed while saving. Reload and try again."))?;
            audit_candidate(ctx, placement.org_id, "timesheet.created", id).await?;
            id
        }
    };
    Timesheet::find(id).await?.ok_or_else(not_found)
}

/// Opens a fresh approval link for a timesheet, revoking any earlier one.
async fn issue_approval(timesheet_id: Uuid) -> laravel::Result<Uuid> {
    let (approval_id, at) = (laravel::str::uuid(), now());
    let (_, hash) = timesheet_approval_token(approval_id);
    let expires = at.checked_add(LINK_TTL).unwrap_or(at);
    db::query!(
        "UPDATE timesheet_approvals SET revoked_at = {at}
         WHERE timesheet_id IN (SELECT id FROM timesheets WHERE (setup_id, period_end) =
             (SELECT setup_id, period_end FROM timesheets WHERE id = {timesheet_id}))
           AND decided_at IS NULL AND revoked_at IS NULL"
    )
    .update()
    .await?;
    db::query!(
        "INSERT INTO timesheet_approvals (id, timesheet_id, token_hash, purpose, expires_at, created_at)
         VALUES ({approval_id}, {timesheet_id}, {hash}, 'timesheet_approval', {expires}, {at})"
    )
    .insert()
    .await?;
    Ok(approval_id)
}

/// Submits the period for approval and emails the approver a fresh single-decision link.
pub async fn submit(ctx: &CandidateContext, setup_id: Uuid, end: Date) -> laravel::Result<Timesheet> {
    let (setup, placement) = setup_for_candidate(ctx, setup_id).await?;
    check_period(&setup, end)?;
    let sheet = latest(setup.id, end)
        .await?
        .ok_or_else(|| bad("Enter your time for this period first."))?;
    match sheet.status {
        TimesheetStatus::Draft | TimesheetStatus::Queried => {}
        TimesheetStatus::Submitted => return Err(conflict("This timesheet is already waiting for approval.")),
        TimesheetStatus::Approved => return Err(conflict("This timesheet is already approved.")),
    }
    if sheet.entries.0.is_empty() {
        return Err(bad("Enter your time for at least one day before submitting."));
    }

    let id = sheet.id;
    let approval_id = db::transaction(async |_| {
        let at = now();
        let moved = db::query!(
            "UPDATE timesheets SET status = 'submitted', submitted_at = {at}, updated_at = {at}
             WHERE id = {id} AND status IN ('draft', 'queried')"
        )
        .update()
        .await?;
        if moved == 0 {
            return Err(conflict(
                "This timesheet changed while submitting. Reload and try again.",
            ));
        }
        issue_approval(id).await
    })
    .await?;

    audit_candidate(ctx, placement.org_id, "timesheet.submitted", id).await?;
    audit_system(
        placement.org_id,
        "timesheet_approval.issued",
        "timesheet_approval",
        &approval_id.to_string(),
    )
    .await?;
    crate::jobs::timesheets::SendApprovalRequest { approval_id }
        .dispatch()
        .await?;

    Timesheet::find(id).await?.ok_or_else(not_found)
}

/// Starts a correction of an approved period: a new draft revision with the same entries. The
/// approved revision stays as history and in exports until the correction is approved.
pub async fn start_correction(ctx: &CandidateContext, setup_id: Uuid, end: Date) -> laravel::Result<Timesheet> {
    let (setup, placement) = setup_for_candidate(ctx, setup_id).await?;
    check_period(&setup, end)?;
    let sheet = latest(setup.id, end).await?.ok_or_else(not_found)?;
    if sheet.status != TimesheetStatus::Approved {
        return Err(conflict("Only an approved timesheet can be corrected."));
    }
    let (source, next) = (sheet.id, sheet.revision + 1);
    let id: Uuid = db::query!(
        "INSERT INTO timesheets (setup_id, org_id, period_start, period_end, revision, entries, notes_encrypted, total)
         SELECT setup_id, org_id, period_start, period_end, {next}, entries, notes_encrypted, total FROM timesheets WHERE id = {source}
         ON CONFLICT (setup_id, period_end, revision) DO NOTHING
         RETURNING id"
    )
    .scalar()
    .await?
    .ok_or_else(|| conflict("A correction is already in progress."))?;
    audit_candidate(ctx, placement.org_id, "timesheet.revision_created", id).await?;
    Timesheet::find(id).await?.ok_or_else(not_found)
}

pub async fn approval_comments(setup: &TimesheetSetup, timesheet_id: Uuid) -> laravel::Result<Vec<Value>> {
    let rows = TimesheetApproval::query()
        .filter(TimesheetApproval::timesheet_id.eq(timesheet_id) & TimesheetApproval::decided_at.is_not_null())
        .order_by(TimesheetApproval::decided_at.desc())
        .get()
        .await?;
    let mut out = Vec::new();
    for row in rows {
        let comment = match &row.comment_encrypted {
            Some(sealed) => Some(keys::decrypt_field_with_key(sealed, &setup_key(setup).await?)?),
            None => None,
        };
        out.push(json!({ "decision": row.decision, "decidedAt": row.decided_at, "comment": comment }));
    }
    Ok(out)
}

/// The contractor's view of one timesheet revision.
pub async fn sheet_json(setup: &TimesheetSetup, sheet: &Timesheet) -> laravel::Result<Value> {
    let notes = notes(setup, sheet).await?;
    let entries: Vec<Value> = sheet
        .entries
        .0
        .iter()
        .map(|e| json!({ "date": e.date, "quantity": e.quantity, "note": notes.get(&e.date) }))
        .collect();
    let notes_only: Vec<Value> = notes
        .iter()
        .filter(|(date, _)| !sheet.entries.0.iter().any(|e| e.date == **date))
        .map(|(date, note)| json!({ "date": date, "quantity": 0.0, "note": note }))
        .collect();
    let mut days: Vec<Value> = entries.into_iter().chain(notes_only).collect();
    days.sort_by(|a, b| a["date"].as_str().cmp(&b["date"].as_str()));
    Ok(json!({
        "id": sheet.id, "revision": sheet.revision, "status": sheet.status, "total": sheet.total,
        "days": days, "submittedAt": sheet.submitted_at, "approvedAt": sheet.approved_at,
        "decisions": approval_comments(setup, sheet.id).await?,
    }))
}

// --- Approver link ------------------------------------------------------------------------

pub async fn find_approval(raw: &str) -> laravel::Result<Option<TimesheetApproval>> {
    TimesheetApproval::query()
        .filter(TimesheetApproval::token_hash.eq(sha256_hex(raw)))
        .first()
        .await
}

pub fn check_approval(approval: &TimesheetApproval) -> Result<(), Closed> {
    if approval.revoked_at.is_some() {
        return Err(Closed::Revoked);
    }
    if approval.decided_at.is_some() {
        return Err(Closed::Completed);
    }
    if approval.expires_at < now() {
        return Err(Closed::Expired);
    }
    Ok(())
}

/// An open link with its timesheet, setup and placement, or why it can't be used.
pub struct OpenApproval {
    pub approval: TimesheetApproval,
    pub timesheet: Timesheet,
    pub setup: TimesheetSetup,
    pub placement: Placement,
}

pub async fn open_approval(raw: &str) -> laravel::Result<Result<OpenApproval, Closed>> {
    let Some(approval) = find_approval(raw).await? else {
        return Ok(Err(Closed::Invalid));
    };
    if let Err(closed) = check_approval(&approval) {
        return Ok(Err(closed));
    }
    let Some(timesheet) = Timesheet::find(approval.timesheet_id).await? else {
        return Ok(Err(Closed::Invalid));
    };
    let Some(setup) = TimesheetSetup::find(timesheet.setup_id).await? else {
        return Ok(Err(Closed::Invalid));
    };
    let Some(placement) = placement(setup.submission_id).await?.filter(|p| !p.purged) else {
        return Ok(Err(Closed::Invalid));
    };
    if timesheet.status != TimesheetStatus::Submitted {
        return Ok(Err(Closed::Revoked));
    }
    Ok(Ok(OpenApproval {
        approval,
        timesheet,
        setup,
        placement,
    }))
}

/// Exactly what the approver may see: first name, role, period, days and total. No rates, no
/// other contractors, no contact details.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalView {
    pub org_name: String,
    pub contractor_first_name: String,
    pub role_title: String,
    pub period: String,
    pub unit: TimesheetUnit,
    pub days: Vec<ApprovalDay>,
    pub total: String,
    pub expires_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalDay {
    pub date: Date,
    pub label: String,
    pub quantity: String,
    pub note: Option<String>,
}

pub async fn approval_view(open: &OpenApproval) -> laravel::Result<ApprovalView> {
    let notes = notes(&open.setup, &open.timesheet).await?;
    let org_name: String = db::query!("SELECT name FROM organisations WHERE id = {open.placement.org_id}")
        .scalar()
        .await?
        .unwrap_or_default();
    let unit = open.setup.unit;
    let days = period_dates(open.timesheet.period_end)
        .into_iter()
        .map(|date| {
            let quantity = open
                .timesheet
                .entries
                .0
                .iter()
                .find(|e| e.date == date)
                .map_or(0.0, |e| e.quantity);
            ApprovalDay {
                date,
                label: date.strftime("%a %-d %b").to_string(),
                quantity: format_quantity(quantity, unit),
                note: notes.get(&date).cloned(),
            }
        })
        .collect();
    Ok(ApprovalView {
        org_name,
        contractor_first_name: open.placement.contractor_first_name(),
        role_title: open.placement.role_title.clone(),
        period: period_label(open.timesheet.period_end),
        unit,
        days,
        total: format_quantity(open.timesheet.total, unit),
        expires_at: open.approval.expires_at,
    })
}

pub enum Decision {
    Approve,
    Query(String),
}

/// Records the approver's one decision. The claim is atomic, so a forwarded or replayed link
/// can't decide twice.
pub async fn decide(raw: &str, decision: Decision) -> laravel::Result<Result<Uuid, Closed>> {
    let open = match open_approval(raw).await? {
        Ok(open) => open,
        Err(closed) => return Ok(Err(closed)),
    };
    let comment = match &decision {
        Decision::Query(text) => {
            let text = text.trim();
            if text.is_empty() {
                laravel::validation::invalid!(comment => "Tell the contractor what needs to change.");
            }
            if text.chars().count() > MAX_COMMENT {
                laravel::validation::invalid!(comment => "Keep the comment under 2,000 characters.");
            }
            Some(keys::encrypt_field_with_key(text, &setup_key(&open.setup).await?)?)
        }
        Decision::Approve => None,
    };
    let (label, status) = match decision {
        Decision::Approve => ("approved", "approved"),
        Decision::Query(_) => ("queried", "queried"),
    };

    let (approval_id, timesheet_id) = (open.approval.id, open.timesheet.id);
    let decided = db::transaction(async |_| {
        let at = now();
        let claimed = db::query!(
            "UPDATE timesheet_approvals SET decided_at = {at}, decision = {label}, comment_encrypted = {comment}
             WHERE id = {approval_id} AND decided_at IS NULL AND revoked_at IS NULL AND expires_at > {at}"
        )
        .update()
        .await?;
        if claimed == 0 {
            return Ok(false);
        }
        let approved_at = (status == "approved").then_some(at);
        db::query!(
            "UPDATE timesheets SET status = {status}, approved_at = {approved_at}, updated_at = {at}
             WHERE id = {timesheet_id} AND status = 'submitted'"
        )
        .update()
        .await?;
        Ok(true)
    })
    .await?;
    if !decided {
        return Ok(Err(Closed::Completed));
    }

    let actor = approval_id.to_string();
    audit::record(
        Entry::new(
            ActorType::LinkResponder,
            Some(&actor),
            &format!("timesheet.{label}"),
            "timesheet",
            Some(&timesheet_id.to_string()),
        )
        .org(open.placement.org_id)
        .meta(&RequestMeta::current()),
    )
    .await?;
    if status == "queried" {
        crate::jobs::timesheets::NotifyContractorQueried { timesheet_id }
            .dispatch()
            .await?;
    }
    Ok(Ok(timesheet_id))
}

// --- Recruiter board ----------------------------------------------------------------------

struct SetupRow {
    setup: TimesheetSetup,
    placement: Placement,
}

/// Setups the caller may see: everything for org-wide roles, their own roles' otherwise.
async fn visible_setups(ctx: &OrgContext) -> laravel::Result<Vec<SetupRow>> {
    let (org, me, all) = (ctx.org_id, &ctx.user_id, ctx.can(Permission::SubmissionsViewAll));
    let ids: Vec<Uuid> = db::query!(
        "SELECT ts.id FROM timesheet_setups ts JOIN submissions s ON s.id = ts.submission_id
         JOIN requests r ON r.id = s.request_id
         WHERE ts.org_id = {org} AND r.org_id = {org} AND s.purged_at IS NULL AND ({all} OR r.created_by = {me})
         ORDER BY ts.created_at"
    )
    .select()
    .await?
    .iter()
    .map(|r| r.try_get("id"))
    .collect::<laravel::Result<_>>()?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let setups = TimesheetSetup::query()
        .filter(TimesheetSetup::id.is_in(&ids))
        .order_by(TimesheetSetup::created_at.asc())
        .get()
        .await?;
    let mut rows = Vec::new();
    for setup in setups {
        if let Some(placement) = placement(setup.submission_id).await? {
            rows.push(SetupRow { setup, placement });
        }
    }
    Ok(rows)
}

/// The latest revision of every period for these setups.
async fn latest_revisions(setup_ids: &[Uuid]) -> laravel::Result<Vec<Timesheet>> {
    if setup_ids.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<Uuid> = db::query!(
        "SELECT DISTINCT ON (setup_id, period_end) id FROM timesheets WHERE setup_id IN ({...setup_ids})
         ORDER BY setup_id, period_end, revision DESC"
    )
    .select()
    .await?
    .iter()
    .map(|r| r.try_get("id"))
    .collect::<laravel::Result<_>>()?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Timesheet::query()
        .filter(Timesheet::id.is_in(&ids))
        .order_by(Timesheet::period_end.desc())
        .get()
        .await
}

fn start_of_week(today: Date) -> Timestamp {
    let monday = shift(today, -i64::from(today.weekday().to_monday_zero_offset()));
    monday.in_tz(ZONE).map(|z| z.timestamp()).unwrap_or_else(|_| now())
}

/// Missing, awaiting approval (with age), queried, approved this week, and placements ready to
/// set up.
pub async fn board(ctx: &OrgContext) -> laravel::Result<Value> {
    let setups = visible_setups(ctx).await?;
    let setup_ids: Vec<Uuid> = setups.iter().map(|s| s.setup.id).collect();
    let sheets = latest_revisions(&setup_ids).await?;
    let (today, at) = (today(), now());
    let week_start = start_of_week(today);

    let base = |row: &SetupRow, end: Date| {
        json!({
            "setupId": row.setup.id, "submissionId": row.placement.submission_id, "requestId": row.placement.request_id,
            "contractor": row.placement.contractor_name, "roleTitle": row.placement.role_title,
            "periodEnd": end, "period": period_label(end), "unit": row.setup.unit,
        })
    };

    let (mut missing, mut awaiting, mut queried, mut approved) = (vec![], vec![], vec![], vec![]);
    for row in &setups {
        let mine: Vec<&Timesheet> = sheets.iter().filter(|t| t.setup_id == row.setup.id).collect();
        let ended = open_periods(&row.setup, today)
            .into_iter()
            .filter(|end| *end < today)
            .rev()
            .take(MISSING_LOOKBACK_PERIODS as usize);
        for end in ended {
            let submitted = mine
                .iter()
                .any(|t| t.period_end == end && t.status != TimesheetStatus::Draft);
            if !submitted {
                let mut item = base(row, end);
                item["daysOverdue"] = json!(end.until(today).map(|s| s.get_days()).unwrap_or(0));
                missing.push(item);
            }
        }

        for sheet in mine {
            let mut item = base(row, sheet.period_end);
            item["timesheetId"] = json!(sheet.id);
            item["revision"] = json!(sheet.revision);
            item["total"] = json!(format_quantity(sheet.total, row.setup.unit));
            item["overExpected"] = json!(row.setup.expected_quantity.is_some_and(|e| sheet.total > e));
            match sheet.status {
                TimesheetStatus::Submitted => {
                    let submitted = sheet.submitted_at.unwrap_or(sheet.updated_at);
                    let age = at.duration_since(submitted).as_hours() / 24;
                    let link_expired = db::query!(
                        "SELECT 1 FROM timesheet_approvals WHERE timesheet_id = {sheet.id} AND decided_at IS NULL
                           AND revoked_at IS NULL AND expires_at > {at}"
                    )
                    .select_one()
                    .await?
                    .is_none();
                    item["submittedAt"] = json!(submitted);
                    item["ageDays"] = json!(age);
                    item["escalated"] = json!(age >= APPROVER_REMINDER_DAYS[1] || link_expired);
                    item["linkExpired"] = json!(link_expired);
                    awaiting.push(item);
                }
                TimesheetStatus::Queried => {
                    item["queriedAt"] = json!(sheet.updated_at);
                    queried.push(item);
                }
                TimesheetStatus::Approved if sheet.approved_at.is_some_and(|a| a >= week_start) => {
                    item["approvedAt"] = json!(sheet.approved_at);
                    approved.push(item);
                }
                _ => {}
            }
        }
    }
    awaiting.sort_by_key(|i| std::cmp::Reverse(i["ageDays"].as_i64()));

    let configured = {
        let mut list = Vec::new();
        for row in &setups {
            let approver = approver(&row.setup).await?;
            list.push(json!({
                "setupId": row.setup.id, "submissionId": row.placement.submission_id,
                "contractor": row.placement.contractor_name, "roleTitle": row.placement.role_title,
                "approverName": approver.name, "approverEmail": approver.email,
                "periodEndWeekday": row.setup.period_end_weekday, "unit": row.setup.unit,
                "expectedQuantity": row.setup.expected_quantity, "startsOn": row.setup.starts_on,
            }));
        }
        list
    };

    let (org, me, all) = (ctx.org_id, &ctx.user_id, ctx.can(Permission::SubmissionsViewAll));
    let ready = if ctx.can(Permission::RequestsCreate) {
        db::query!(
            "SELECT s.id, r.id AS request_id, r.title, u.name, s.candidate_account_id IS NOT NULL AS has_account
             FROM submissions s JOIN requests r ON r.id = s.request_id
             LEFT JOIN candidate_accounts c ON c.id = s.candidate_account_id LEFT JOIN \"user\" u ON u.id = c.user_id
             WHERE r.org_id = {org} AND s.status = 'placed' AND s.purged_at IS NULL AND ({all} OR r.created_by = {me})
               AND NOT EXISTS (SELECT 1 FROM timesheet_setups ts WHERE ts.submission_id = s.id)
             ORDER BY s.updated_at DESC"
        )
        .select()
        .await?
        .iter()
        .map(|r| {
            Ok(json!({
                "submissionId": r.try_get::<Uuid>("id")?, "requestId": r.try_get::<Uuid>("request_id")?,
                "roleTitle": r.try_get::<String>("title")?,
                "contractor": r.try_get::<Option<String>>("name")?,
                "hasAccount": r.try_get::<bool>("has_account")?,
            }))
        })
        .collect::<laravel::Result<Vec<_>>>()?
    } else {
        Vec::new()
    };

    let mut periods: Vec<Date> = sheets
        .iter()
        .filter(|t| t.status == TimesheetStatus::Approved || t.revision > 1)
        .map(|t| t.period_end)
        .collect();
    periods.sort_unstable_by(|a, b| b.cmp(a));
    periods.dedup();

    Ok(json!({
        "missing": missing, "awaiting": awaiting, "queried": queried, "approvedThisWeek": approved,
        "ready": ready, "configured": configured,
        "exportPeriods": periods.iter().map(|end| json!({ "periodEnd": end, "label": period_label(*end) })).collect::<Vec<_>>(),
    }))
}

// --- Reminders ----------------------------------------------------------------------------

/// Whether anything was submitted for the period, whatever happened to it since.
pub async fn was_submitted(setup_id: Uuid, end: Date) -> laravel::Result<bool> {
    Ok(db::query!(
        "SELECT 1 FROM timesheets WHERE setup_id = {setup_id} AND period_end = {end} AND submitted_at IS NOT NULL"
    )
    .select_one()
    .await?
    .is_some())
}

pub struct ReminderRequest {
    pub missing: Vec<(Uuid, Date)>,
    pub awaiting: Vec<Uuid>,
}

/// The recruiter's bulk "send reminder": the contractor for a missing period, the approver for a
/// timesheet awaiting approval. At most one manual reminder per item per day.
pub async fn send_reminders(ctx: &OrgContext, request: ReminderRequest) -> laravel::Result<usize> {
    let visible = visible_setups(ctx).await?;
    let find = |setup_id: Uuid| visible.iter().find(|row| row.setup.id == setup_id);
    let day = today();
    let mut sent = 0;

    for (setup_id, end) in request.missing {
        let Some(row) = find(setup_id) else {
            return Err(not_found());
        };
        if !open_periods(&row.setup, day).contains(&end) || was_submitted(setup_id, end).await? {
            continue;
        }
        let key = format!("timesheet/manual-reminder:{setup_id}:{end}:{day}");
        let outcome = crate::jobs::ledger::once(&key, || {
            crate::jobs::timesheets::email_contractor(&row.setup, end, true)
        })
        .await?;
        if outcome == crate::jobs::ledger::Outcome::Ran {
            audit_org(ctx, "timesheet.reminder_sent", "timesheet_setup", &setup_id.to_string()).await?;
            sent += 1;
        }
    }

    for timesheet_id in request.awaiting {
        let sheet = Timesheet::find(timesheet_id)
            .await?
            .filter(|t| find(t.setup_id).is_some())
            .ok_or_else(not_found)?;
        if sheet.status != TimesheetStatus::Submitted {
            continue;
        }
        let at = now();
        let open: Option<Uuid> = db::query!(
            "SELECT id FROM timesheet_approvals WHERE timesheet_id = {timesheet_id} AND decided_at IS NULL
               AND revoked_at IS NULL AND expires_at > {at} ORDER BY created_at DESC LIMIT 1"
        )
        .scalar()
        .await?;
        let approval_id = match open {
            Some(id) => id,
            // The link expired unanswered: a reminder needs a working link...
            None => {
                let id = db::transaction(async |_| issue_approval(timesheet_id).await).await?;
                audit_org(ctx, "timesheet_approval.issued", "timesheet_approval", &id.to_string()).await?;
                id
            }
        };
        let key = format!("timesheet/manual-approval-reminder:{timesheet_id}:{day}");
        let outcome =
            crate::jobs::ledger::once(&key, || crate::jobs::timesheets::email_approver(approval_id, true)).await?;
        if outcome == crate::jobs::ledger::Outcome::Ran {
            audit_org(
                ctx,
                "timesheet.approval_reminder_sent",
                "timesheet",
                &timesheet_id.to_string(),
            )
            .await?;
            sent += 1;
        }
    }
    Ok(sent)
}

// --- Export -------------------------------------------------------------------------------

/// Approved quantities for one period, for the agency's payroll or invoicing system to import.
/// The latest approved revision of each timesheet; never rates.
pub async fn approved_csv(ctx: &OrgContext, end: Date) -> laravel::Result<String> {
    use crate::http::handlers::exports::csv_cell;

    let visible = visible_setups(ctx).await?;
    let ids: Vec<Uuid> = visible.iter().map(|r| r.setup.id).collect();
    let mut lines = vec![
        [
            "contractor",
            "role",
            "period_start",
            "period_end",
            "quantity",
            "unit",
            "revision",
            "approver",
            "approved_at",
        ]
        .map(csv_cell)
        .join(","),
    ];
    if !ids.is_empty() {
        let sheets = Timesheet::query()
            .filter(
                Timesheet::setup_id.is_in(&ids)
                    & Timesheet::period_end.eq(end)
                    & Timesheet::status.eq(TimesheetStatus::Approved),
            )
            .order_by(Timesheet::revision.desc())
            .get()
            .await?;
        for row in &visible {
            let Some(sheet) = sheets.iter().find(|t| t.setup_id == row.setup.id) else {
                continue;
            };
            let approver = approver(&row.setup).await?;
            let approved_at = sheet
                .approved_at
                .map(|t| t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
                .unwrap_or_default();
            let cells = [
                row.placement.contractor_name.clone(),
                row.placement.role_title.clone(),
                sheet.period_start.to_string(),
                sheet.period_end.to_string(),
                format!("{}", sheet.total),
                row.setup.unit.label().to_owned(),
                sheet.revision.to_string(),
                approver.name,
                approved_at,
            ];
            lines.push(cells.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(","));
        }
    }

    audit_org(ctx, "timesheet.export.csv", "timesheet_period", &end.to_string()).await?;
    Ok(lines.join("\n"))
}

// --- Status for the API -------------------------------------------------------------------

pub async fn org_status(ctx: &OrgContext, end: Option<Date>) -> laravel::Result<Vec<Value>> {
    let visible = visible_setups(ctx).await?;
    let ids: Vec<Uuid> = visible.iter().map(|r| r.setup.id).collect();
    let sheets = latest_revisions(&ids).await?;
    Ok(sheets
        .iter()
        .filter(|t| end.is_none_or(|e| t.period_end == e))
        .filter_map(|t| {
            let row = visible.iter().find(|r| r.setup.id == t.setup_id)?;
            Some(json!({
                "id": t.id, "setupId": t.setup_id, "submissionId": row.placement.submission_id,
                "roleId": row.placement.request_id, "roleTitle": row.placement.role_title,
                "periodStart": t.period_start, "periodEnd": t.period_end, "revision": t.revision,
                "status": t.status, "quantity": t.total, "unit": row.setup.unit,
                "submittedAt": t.submitted_at, "approvedAt": t.approved_at,
            }))
        })
        .collect())
}

/// The contractor's placements with each open period's latest status.
pub async fn candidate_overview(ctx: &CandidateContext) -> laravel::Result<Vec<Value>> {
    let account = ctx.candidate_account_id;
    let ids: Vec<Uuid> = db::query!(
        "SELECT ts.id FROM timesheet_setups ts JOIN submissions s ON s.id = ts.submission_id
         WHERE s.candidate_account_id = {account} AND s.purged_at IS NULL ORDER BY ts.created_at"
    )
    .select()
    .await?
    .iter()
    .map(|r| r.try_get("id"))
    .collect::<laravel::Result<_>>()?;

    let day = today();
    let sheets = latest_revisions(&ids).await?;
    let mut out = Vec::new();
    for id in ids {
        let (setup, placement) = setup_for_candidate(ctx, id).await?;
        let org_name: String = db::query!("SELECT name FROM organisations WHERE id = {placement.org_id}")
            .scalar()
            .await?
            .unwrap_or_default();
        let periods: Vec<Value> = open_periods(&setup, day)
            .into_iter()
            .rev()
            .map(|end| {
                let sheet = sheets.iter().find(|t| t.setup_id == setup.id && t.period_end == end);
                json!({
                    "periodEnd": end, "periodStart": period_start(end), "label": period_label(end),
                    "status": sheet.map(|t| t.status), "revision": sheet.map(|t| t.revision),
                    "total": sheet.map(|t| t.total), "ended": end < day, "current": end >= day,
                })
            })
            .collect();
        out.push(json!({
            "setupId": setup.id, "submissionId": placement.submission_id, "roleTitle": placement.role_title,
            "orgName": org_name, "unit": setup.unit, "expectedQuantity": setup.expected_quantity,
            "periodEndWeekday": setup.period_end_weekday, "periods": periods,
        }));
    }
    Ok(out)
}

// --- Retention ----------------------------------------------------------------------------

/// Shreds and deletes a submission's timesheets inside the purge transaction. Audit events keep
/// only IDs; the approvers' network data is scrubbed like a link responder's.
pub async fn purge_for_submission(submission_id: Uuid) -> laravel::Result<()> {
    let Some(setup) = setup_by_submission(submission_id).await? else {
        return Ok(());
    };
    keys::shred_data_key(setup.dek_id).await?;
    let setup_id = setup.id;
    db::query!(
        "UPDATE audit_events SET ip = NULL, user_agent = NULL WHERE actor_type = 'link_responder'
           AND actor_id IN (SELECT a.id::text FROM timesheet_approvals a JOIN timesheets t ON t.id = a.timesheet_id
                            WHERE t.setup_id = {setup_id})"
    )
    .update()
    .await?;
    db::query!("DELETE FROM timesheet_setups WHERE id = {setup_id}")
        .delete()
        .await?;
    Ok(())
}

/// Every live setup, for the scheduled contractor reminders.
pub async fn active_setups() -> laravel::Result<Vec<TimesheetSetup>> {
    let ids: Vec<Uuid> = db::query!(
        "SELECT ts.id FROM timesheet_setups ts JOIN submissions s ON s.id = ts.submission_id
         WHERE s.purged_at IS NULL AND s.status NOT IN ('withdrawn', 'declined')"
    )
    .select()
    .await?
    .iter()
    .map(|r| r.try_get("id"))
    .collect::<laravel::Result<_>>()?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    TimesheetSetup::query()
        .filter(TimesheetSetup::id.is_in(&ids))
        .get()
        .await
}

pub fn reminder_cutoff(days_after: i64) -> Timestamp {
    let at = now();
    at.checked_sub(days(days_after)).unwrap_or(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(s: &str) -> Date {
        s.parse().unwrap()
    }

    #[test]
    fn periods_end_on_the_chosen_weekday() {
        // 2026-12-02 is a Wednesday.
        assert_eq!(period_end_for(date("2026-12-02"), 7), date("2026-12-06"));
        assert_eq!(period_end_for(date("2026-12-06"), 7), date("2026-12-06"));
        assert_eq!(period_end_for(date("2026-12-02"), 5), date("2026-12-04"));
        assert_eq!(period_end_for(date("2026-12-05"), 5), date("2026-12-11"));
        assert_eq!(period_start(date("2026-12-06")), date("2026-11-30"));
        assert_eq!(period_dates(date("2026-12-06")).len(), 7);
    }

    #[test]
    fn quantities_read_plainly() {
        assert_eq!(format_quantity(38.5, TimesheetUnit::Hours), "38.5 hours");
        assert_eq!(format_quantity(5.0, TimesheetUnit::Days), "5 days");
        assert_eq!(format_quantity(7.25, TimesheetUnit::Hours), "7.25 hours");
    }
}
