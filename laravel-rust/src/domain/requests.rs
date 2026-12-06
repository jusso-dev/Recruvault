//! Role (request) rules shared by the dashboard and the REST API, so they live in one place.

use std::collections::BTreeSet;

use laravel::db::{self, Json};
use laravel::str::Uuid;
use laravel::time::{SignedDuration, Timestamp};
use serde::Deserialize;

use crate::access::guards::OrgContext;
use crate::audit::{self, Entry};
use crate::domain::fields::{
    self, DEFAULT_REQUEST_FIELD_KEYS, EMPLOYMENT_TYPES, ROLE_REQUEST_FIELD_KEYS, SALARY_PERIODS, WORK_ARRANGEMENTS,
};
use crate::domain::review::{assert_submission_access, can_manage_request};
use crate::domain::tokens::delivery_link_token;
use crate::http::RequestMeta;
use crate::jobs::{DeliverRequest, NotifyMatchingSeekers, RefreshPoolSuggestions};
use crate::models::{ActorType, JobRequest, ViewMode};

const DEFAULT_LINK_TTL: SignedDuration = SignedDuration::from_hours(14 * 24);
const RETRY_WINDOW: SignedDuration = SignedDuration::from_mins(2);

fn bad(message: &str) -> laravel::Error {
    laravel::abort_with(400, message)
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewRequest {
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub employment_type: Option<String>,
    pub work_arrangement: Option<String>,
    pub salary_min: Option<i32>,
    pub salary_max: Option<i32>,
    pub salary_period: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    pub consent_purpose: Option<String>,
    #[serde(default)]
    pub listed: bool,
    pub jd_view_mode: Option<ViewMode>,
    pub expires_at: Option<Timestamp>,
    #[serde(default)]
    pub field_keys: Vec<String>,
    /// Adds resume and cover letter unless explicitly `false`.
    pub include_defaults: Option<bool>,
    pub opportunity_ref: Option<String>,
    #[serde(default)]
    pub representation_required: bool,
}

fn validate(input: &NewRequest) -> laravel::Result<(String, Vec<String>, BTreeSet<String>)> {
    let title = input.title.trim().to_owned();
    if title.is_empty() {
        return Err(bad("title is required."));
    }
    let allowed = |value: &Option<String>, list: &[&str]| value.as_deref().is_none_or(|v| list.contains(&v));
    if !allowed(&input.employment_type, &EMPLOYMENT_TYPES) {
        return Err(bad("Unsupported employmentType."));
    }
    if !allowed(&input.work_arrangement, &WORK_ARRANGEMENTS) {
        return Err(bad("Unsupported workArrangement."));
    }
    if !allowed(&input.salary_period, &SALARY_PERIODS) {
        return Err(bad("Unsupported salaryPeriod."));
    }
    let negative = input.salary_min.is_some_and(|v| v < 0) || input.salary_max.is_some_and(|v| v < 0);
    let inverted = matches!((input.salary_min, input.salary_max), (Some(min), Some(max)) if min > max);
    if negative || inverted {
        return Err(bad("Invalid salary or rate range."));
    }

    let mut skills: Vec<String> = Vec::new();
    for skill in input.skills.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if !skills.iter().any(|s| s == skill) {
            skills.push(skill.to_owned());
        }
    }
    skills.truncate(30);
    if skills.iter().any(|s| s.chars().count() > 80) {
        return Err(bad("Each skill or keyword must be 80 characters or fewer."));
    }

    let mut keys: BTreeSet<String> = input.field_keys.iter().cloned().collect();
    if input.include_defaults != Some(false) {
        keys.extend(DEFAULT_REQUEST_FIELD_KEYS.iter().map(|k| k.to_string()));
    }
    if keys.iter().any(|k| !ROLE_REQUEST_FIELD_KEYS.contains(&k.as_str())) {
        return Err(bad(
            "Roles may only request clearance level, clearance ID, resume, and cover letter/suitability statement.",
        ));
    }
    if keys.is_empty() {
        return Err(bad("Select at least one field to request."));
    }

    Ok((title, skills, keys))
}

pub async fn create(ctx: &OrgContext, input: NewRequest) -> laravel::Result<Uuid> {
    let (title, skills, keys) = validate(&input)?;
    let opportunity_ref = crate::domain::representation::normalise_ref(input.opportunity_ref.as_deref())?;
    let listed = input.listed;
    let jd_view_mode = input.jd_view_mode.unwrap_or(ViewMode::ViewOnly);

    let request_id = db::transaction(async |_| {
        let request = laravel::model::create!(JobRequest {
            org_id: ctx.org_id,
            created_by: &ctx.user_id,
            title: &title,
            description: input.description.clone(),
            location: input.location.clone(),
            employment_type: input.employment_type.clone(),
            work_arrangement: input.work_arrangement.clone(),
            salary_min: input.salary_min,
            salary_max: input.salary_max,
            salary_period: input.salary_period.clone(),
            skills: Json(skills.clone()),
            status: crate::models::RequestStatus::Open,
            listed,
            expires_at: input.expires_at,
            consent_required: true,
            consent_purpose: input.consent_purpose.clone(),
            jd_view_mode,
            opportunity_ref: opportunity_ref.clone(),
            representation_required: input.representation_required,
        })
        .await?;

        // Field order follows the library, so forms read the same whichever order keys arrive in...
        let ordered = fields::FIELD_LIBRARY.iter().filter(|f| keys.contains(f.key));
        for (sort_order, def) in ordered.enumerate() {
            let (request_id, sort_order) = (request.id, sort_order as i32);
            let kind = serde_json::to_value(def.kind)?.as_str().unwrap_or_default().to_owned();
            db::query!(
                "INSERT INTO request_fields (request_id, key, type, label, help_text, required, sensitive, sort_order)
                 VALUES ({request_id}, {def.key}, {kind}, {def.label}, {def.help_text}, true, {def.sensitive}, {sort_order})"
            )
            .insert()
            .await?;
        }

        if listed && !skills.is_empty() {
            NotifyMatchingSeekers { request_id: request.id }.dispatch().await?;
        }
        RefreshPoolSuggestions { request_id: request.id }.dispatch().await?;
        Ok(request.id)
    })
    .await?;

    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            "request.created",
            "request",
            Some(&request_id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await?;

    Ok(request_id)
}

pub enum Recipient {
    Email(String),
    CandidateHandle(String),
}

/// Sends a role's secure link to an address, or to a discoverable candidate by opaque handle,
/// resolved server-side so the caller never sees their email.
pub async fn send(
    ctx: &OrgContext,
    request_id: Uuid,
    recipient: Recipient,
    phone: Option<&str>,
) -> laravel::Result<()> {
    let request = JobRequest::find(request_id)
        .await?
        .filter(|r| r.org_id == ctx.org_id && can_manage_request(ctx, &r.created_by))
        .ok_or_else(|| laravel::abort_with(404, "Request not found."))?;

    use crate::models::RequestStatus::*;
    if !matches!(request.status, Open | ClosingSoon) {
        return Err(laravel::abort_with(409, "Only open requests can be sent."));
    }
    let now: Timestamp = laravel::now().into();
    if request.expires_at.is_some_and(|at| at < now) {
        return Err(laravel::abort_with(
            409,
            "This request has expired. Update the expiry first.",
        ));
    }

    let email = match recipient {
        Recipient::Email(email) => email.trim().to_lowercase(),
        Recipient::CandidateHandle(handle) => db::query!(
            "SELECT u.email FROM discovery_profiles p JOIN candidate_accounts c ON c.id = p.candidate_account_id
             JOIN \"user\" u ON u.id = c.user_id WHERE p.handle = {handle} AND p.discoverable = true"
        )
        .scalar::<String>()
        .await?
        .ok_or_else(|| laravel::abort_with(404, "No discoverable candidate for that handle."))?
        .to_lowercase(),
    };
    if !looks_like_email(&email) {
        return Err(bad("A valid recipient email or candidateHandle is required."));
    }
    if db::query!("SELECT 1 FROM suppressions WHERE email = {email}")
        .select_one()
        .await?
        .is_some()
    {
        return Err(laravel::abort_with(
            409,
            "That address is suppressed (previously bounced).",
        ));
    }

    queue_delivery(ctx.org_id, &ctx.user_id, &request, &email, phone).await?;
    Ok(())
}

pub fn looks_like_email(value: &str) -> bool {
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !value.chars().any(char::is_whitespace)
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
}

pub struct Queued {
    pub delivery_id: Uuid,
    pub access_token_id: Uuid,
    pub duplicate: bool,
}

/// Commits the access token, the queued delivery, and its job together. A retry of the same send
/// within two minutes returns the queued delivery rather than a second invitation.
pub async fn queue_delivery(
    org_id: Uuid,
    sent_by: &str,
    request: &JobRequest,
    email: &str,
    phone: Option<&str>,
) -> laravel::Result<Queued> {
    let email = email.trim().to_lowercase();
    let request_id = request.id;

    let queued = db::transaction(async |_| {
        let lock = format!("delivery:{request_id}:{email}");
        db::query!("SELECT pg_advisory_xact_lock(hashtext({lock}))").statement().await?;

        let now: Timestamp = laravel::now().into();
        let since = now.checked_sub(RETRY_WINDOW).unwrap_or(now);
        let recent = db::query!(
            "SELECT id, access_token_id FROM deliveries
             WHERE request_id = {request_id} AND channel = 'email' AND recipient = {email} AND created_at > {since} LIMIT 1"
        )
        .select_one()
        .await?;
        if let Some(row) = recent {
            return Ok(Queued { delivery_id: row.try_get("id")?, access_token_id: row.try_get("access_token_id")?, duplicate: true });
        }

        let access_token_id = laravel::str::uuid();
        let (_, token_hash) = delivery_link_token(access_token_id);
        let expires_at = request.expires_at.unwrap_or_else(|| now.checked_add(DEFAULT_LINK_TTL).unwrap_or(now));
        db::query!(
            "INSERT INTO access_tokens (id, request_id, token_hash, recipient_email, recipient_phone, expires_at)
             VALUES ({access_token_id}, {request_id}, {token_hash}, {email}, {phone}, {expires_at})"
        )
        .insert()
        .await?;
        let delivery_id: Uuid = db::query!(
            "INSERT INTO deliveries (request_id, access_token_id, channel, recipient, status)
             VALUES ({request_id}, {access_token_id}, 'email', {email}, 'queued') RETURNING id"
        )
        .scalar()
        .await?
        .expect("inserted delivery");

        DeliverRequest { request_id, delivery_id }.dispatch().await?;
        Ok(Queued { delivery_id, access_token_id, duplicate: false })
    })
    .await?;

    if !queued.duplicate {
        audit::record(
            Entry::new(
                ActorType::OrgUser,
                Some(sent_by),
                "request.sent",
                "access_token",
                Some(&queued.access_token_id.to_string()),
            )
            .org(org_id)
            .meta(&RequestMeta::current()),
        )
        .await?;
    }
    Ok(queued)
}

pub const REQUEST_STATUSES: [&str; 4] = ["open", "closing_soon", "closed", "archived"];

pub async fn set_status(ctx: &OrgContext, request_id: Uuid, status: &str) -> laravel::Result<()> {
    if !REQUEST_STATUSES.contains(&status) {
        return Err(bad("Invalid status."));
    }
    let request = JobRequest::find(request_id)
        .await?
        .filter(|r| r.org_id == ctx.org_id && can_manage_request(ctx, &r.created_by))
        .ok_or_else(|| laravel::abort_with(404, "Request not found."))?;

    // Purge-on-close counts from the first close. Reopening clears it, and a lapsed expiry with
    // it, so neither can purge the reopened role's new applications from an earlier date...
    let reopening = matches!(status, "open" | "closing_soon");
    let now: Timestamp = laravel::now().into();
    let closed_at = if reopening {
        None
    } else {
        Some(request.closed_at.unwrap_or(now))
    };
    let expires_at = if reopening && request.expires_at.is_some_and(|at| at < now) {
        None
    } else {
        request.expires_at
    };

    db::transaction(async |_| {
        db::query!("UPDATE requests SET status = {status}, closed_at = {closed_at}, expires_at = {expires_at} WHERE id = {request_id}")
            .update()
            .await?;
        RefreshPoolSuggestions { request_id }.dispatch().await?;
        Ok(())
    })
    .await?;

    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            &format!("request.status.{status}"),
            "request",
            Some(&request_id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

/// Moves an application to a recruiter stage. Writing is never broader than reading: the same
/// ownership and share gate applies. `hold_courtesy` delays a "not progressing" email by 24 hours
/// so the decision can still be undone.
pub async fn set_submission_status(
    ctx: &OrgContext,
    submission_id: Uuid,
    status: &str,
    hold_courtesy: bool,
) -> laravel::Result<Uuid> {
    if !fields::RECRUITER_APPLICATION_STATUSES.contains(&status) {
        return Err(bad("Invalid status."));
    }
    let (submission, request) = assert_submission_access(ctx, submission_id).await?;
    // A withdrawal is the applicant's decision and a purge is final; a stage change undoes neither...
    if submission.purged_at.is_some() {
        return Err(laravel::abort_with(409, "This application has been deleted."));
    }
    if submission.status == crate::models::SubmissionStatus::Withdrawn {
        return Err(laravel::abort_with(409, "This application was withdrawn."));
    }
    crate::domain::representation::guard_progression(ctx, &submission, &request, status).await?;

    let now: Timestamp = laravel::now().into();
    db::transaction(async |_| {
        crate::domain::rfq::assert_slot_available(request.id, submission_id, status).await?;
        db::query!("UPDATE submissions SET status = {status}, updated_at = {now} WHERE id = {submission_id}")
            .update()
            .await?;
        Ok(())
    })
    .await?;
    if status == "placed" {
        crate::domain::placements::open_for_submission(ctx, request.org_id, submission_id).await?;
    }

    let contributors =
        crate::domain::automation::contributors_to_submission(request.id, submission.candidate_account_id).await?;
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            &format!("submission.status.{status}"),
            "submission",
            Some(&submission_id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current())
        .metadata(crate::domain::automation::human_decision(
            &ctx.user_id,
            status,
            &contributors,
        )),
    )
    .await?;
    crate::domain::courtesy::stage_changed(ctx, &submission, status, hold_courtesy).await?;

    Ok(request.id)
}

async fn audit_org(ctx: &OrgContext, action: &str, target_type: &str, target_id: Uuid) -> laravel::Result<()> {
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            action,
            target_type,
            Some(&target_id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

/// What a saved template pre-fills on the new-role form. Templates never carry the JD file.
#[derive(Clone, Debug, Default, serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateDefinition {
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub employment_type: Option<String>,
    pub work_arrangement: Option<String>,
    pub salary_min: Option<i32>,
    pub salary_max: Option<i32>,
    pub salary_period: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub library_keys: Vec<String>,
    #[serde(default)]
    pub custom_labels: Vec<String>,
    pub jd_view_mode: Option<ViewMode>,
}

pub async fn save_template(ctx: &OrgContext, input: &NewRequest) -> laravel::Result<()> {
    let definition = Json(TemplateDefinition {
        title: input.title.trim().to_owned(),
        description: input.description.clone(),
        location: input.location.clone(),
        employment_type: input.employment_type.clone(),
        work_arrangement: input.work_arrangement.clone(),
        salary_min: input.salary_min,
        salary_max: input.salary_max,
        salary_period: input.salary_period.clone(),
        skills: input.skills.clone(),
        library_keys: input.field_keys.clone(),
        custom_labels: Vec::new(),
        jd_view_mode: input.jd_view_mode,
    });
    let (org, name, by) = (ctx.org_id, input.title.trim(), &ctx.user_id);
    db::query!("INSERT INTO request_templates (org_id, name, created_by, definition) VALUES ({org}, {name}, {by}, {definition})")
        .insert()
        .await?;
    Ok(())
}

pub async fn delete_template(ctx: &OrgContext, template_id: Uuid) -> laravel::Result<()> {
    let org = ctx.org_id;
    let deleted = db::query!("DELETE FROM request_templates WHERE id = {template_id} AND org_id = {org}")
        .delete()
        .await?;
    if deleted == 0 {
        return Err(laravel::abort_with(404, "Template not found."));
    }
    audit_org(ctx, "template.deleted", "request_template", template_id).await
}

/// Revokes a sent link before it's used; works while locked, like other revocations.
pub async fn revoke_link(ctx: &OrgContext, access_token_id: Uuid) -> laravel::Result<Uuid> {
    let org = ctx.org_id;
    let row = db::query!(
        "SELECT t.consumed_at IS NOT NULL AS consumed, t.revoked_at IS NOT NULL AS revoked, t.request_id, r.created_by
         FROM access_tokens t JOIN requests r ON r.id = t.request_id
         WHERE t.id = {access_token_id} AND r.org_id = {org} AND t.purpose = 'request_link'"
    )
    .select_one()
    .await?
    .filter(|r| {
        r.try_get::<String>("created_by")
            .is_ok_and(|by| can_manage_request(ctx, &by))
    })
    .ok_or_else(|| laravel::abort_with(404, "Link not found."))?;
    if row.try_get::<bool>("consumed")? {
        return Err(laravel::abort_with(409, "This link has already been completed."));
    }
    if row.try_get::<bool>("revoked")? {
        return Err(laravel::abort_with(409, "This link is already revoked."));
    }

    let now: Timestamp = laravel::now().into();
    db::transaction(async |_| {
        db::query!("UPDATE access_tokens SET revoked_at = {now} WHERE id = {access_token_id}")
            .update()
            .await?;
        db::query!(
            "UPDATE deliveries SET status = 'failed', updated_at = {now} WHERE access_token_id = {access_token_id}"
        )
        .update()
        .await?;
        Ok(())
    })
    .await?;
    audit_org(ctx, "link.revoked", "access_token", access_token_id).await?;
    row.try_get("request_id")
}

/// Shares grant a reviewer the shared-only read. The caller must be able to review the
/// application themselves, so sharing never grants access they don't hold.
pub async fn share_submission(ctx: &OrgContext, submission_id: Uuid, user_id: &str) -> laravel::Result<()> {
    assert_submission_access(ctx, submission_id).await?;
    if user_id == ctx.user_id {
        return Err(bad("Choose a reviewer other than yourself."));
    }
    let org = ctx.org_id;
    let role: Option<String> = db::query!("SELECT role FROM memberships WHERE org_id = {org} AND user_id = {user_id}")
        .scalar()
        .await?;
    match role.as_deref() {
        None => return Err(bad("That user is not a member of your organisation.")),
        Some("reviewer") => {}
        Some(_) => return Err(bad("Submissions can only be shared with reviewers.")),
    }
    db::query!("INSERT INTO submission_shares (submission_id, user_id) VALUES ({submission_id}, {user_id}) ON CONFLICT DO NOTHING")
        .insert()
        .await?;
    audit_org(ctx, "submission.shared", "submission", submission_id).await
}

pub async fn unshare_submission(ctx: &OrgContext, submission_id: Uuid, user_id: &str) -> laravel::Result<()> {
    let org = ctx.org_id;
    let created_by: String = db::query!(
        "SELECT r.created_by FROM submissions s JOIN requests r ON r.id = s.request_id WHERE s.id = {submission_id} AND r.org_id = {org}"
    )
    .scalar()
    .await?
    .ok_or_else(|| laravel::abort_with(404, "Submission not found."))?;
    if created_by != ctx.user_id && !ctx.can(crate::access::rbac::Permission::UsersManage) {
        return Err(laravel::abort_with(
            403,
            "Only the role owner or an admin can remove sharing.",
        ));
    }
    let removed =
        db::query!("DELETE FROM submission_shares WHERE submission_id = {submission_id} AND user_id = {user_id}")
            .delete()
            .await?;
    if removed == 0 {
        return Err(bad("That reviewer does not have access."));
    }
    audit_org(ctx, "submission.unshared", "submission", submission_id).await
}
