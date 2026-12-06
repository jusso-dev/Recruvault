//! Reference checks. A recruiter asks for references once an application reaches interview; the
//! candidate nominates each referee with consent; each referee answers a questionnaire through
//! their own expiring link. The organisation sees a referee's name, relationship, organisation,
//! status and answers, never their contact details: those are sealed for the system alone, which
//! needs them to send the link and reminders while the organisation's vault is locked.

use std::collections::HashMap;

use laravel::db::{self, Json};
use laravel::str::Uuid;
use laravel::time::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::access::guards::{CandidateContext, OrgContext};
use crate::audit::{self, Entry};
use crate::crypto::keys::{self, KeyMaterial, WrapSpec};
use crate::domain::email_domains::{self, domain_of};
use crate::domain::review::assert_submission_access;
use crate::domain::tokens::{app_url, referee_link_token};
use crate::http::RequestMeta;
use crate::mail::{self, OrgSender};
use crate::models::{
    AccessToken, ActorType, JobRequest, OrgRole, Organisation, QuestionKind, Referee, RefereeQuestion, RefereeStatus,
    Submission, SubmissionStatus, TokenPurpose,
};

pub const REFEREE_NOTICE_VERSION: &str = "referee-2026-12";
pub const LINK_TTL: SignedDuration = SignedDuration::from_hours(14 * 24);
/// Reminders go this long after the link was sent, then stop.
pub const REMINDER_AFTER: [SignedDuration; 2] =
    [SignedDuration::from_hours(2 * 24), SignedDuration::from_hours(5 * 24)];
pub const MAX_ACTIVE_REFEREES: i64 = 5;
const MAX_QUESTIONS: usize = 15;
const MAX_ANSWER_CHARS: usize = 5000;
const SEALED_RECIPIENT: &str = "sealed";
const REDACTED: &str = "redacted";

fn now() -> Timestamp {
    laravel::now().into()
}

fn refuse(message: impl Into<String>) -> laravel::Error {
    laravel::abort_with(422, message)
}

fn not_found() -> laravel::Error {
    laravel::abort_with(404, "Referee not found.")
}

/// Interview or later: asking earlier reads as fishing for leads.
pub fn stage_allows_references(status: SubmissionStatus) -> bool {
    matches!(
        status,
        SubmissionStatus::Interview | SubmissionStatus::Offer | SubmissionStatus::Accepted | SubmissionStatus::Placed
    )
}

// --- Questionnaire ------------------------------------------------------------------------

pub fn default_questions() -> Vec<RefereeQuestion> {
    let question = |key: &str, label: &str, kind, required| RefereeQuestion {
        key: key.into(),
        label: label.into(),
        kind,
        required,
    };
    vec![
        question(
            "capacity",
            "In what capacity did you work with the candidate?",
            QuestionKind::LongText,
            true,
        ),
        question(
            "dates",
            "When did you work together? Approximate dates are fine.",
            QuestionKind::ShortText,
            true,
        ),
        question(
            "strengths",
            "What are the candidate's main strengths?",
            QuestionKind::LongText,
            true,
        ),
        question(
            "development",
            "What areas could the candidate develop further?",
            QuestionKind::LongText,
            true,
        ),
        question(
            "rehire",
            "Would you work with or hire the candidate again?",
            QuestionKind::YesNo,
            true,
        ),
        question(
            "anything_else",
            "Is there anything else you'd like to add?",
            QuestionKind::LongText,
            false,
        ),
    ]
}

pub async fn questions_for(org_id: Uuid) -> laravel::Result<Vec<RefereeQuestion>> {
    let stored: Option<Json<Vec<RefereeQuestion>>> =
        db::query!("SELECT questions FROM reference_templates WHERE org_id = {org_id}")
            .scalar()
            .await?;
    Ok(stored.map(|json| json.0).unwrap_or_else(default_questions))
}

pub struct QuestionInput {
    pub label: String,
    pub kind: String,
    pub required: bool,
}

/// Owners and admins shape the questionnaire; referees already asked keep the questions they saw.
pub async fn save_template(ctx: &OrgContext, input: Vec<QuestionInput>) -> laravel::Result<()> {
    if !matches!(ctx.role, OrgRole::Owner | OrgRole::Admin) {
        return Err(laravel::abort_with(
            403,
            "Only owners and admins can change the reference questions.",
        ));
    }
    if input.is_empty() || input.len() > MAX_QUESTIONS {
        return Err(refuse(format!("Include between 1 and {MAX_QUESTIONS} questions.")));
    }

    let mut questions = Vec::new();
    for (index, item) in input.into_iter().enumerate() {
        let label = item.label.trim().to_owned();
        if label.is_empty() || label.chars().count() > 300 {
            return Err(refuse(format!(
                "Question {} needs a label of up to 300 characters.",
                index + 1
            )));
        }
        let kind = match item.kind.as_str() {
            "short_text" => QuestionKind::ShortText,
            "long_text" => QuestionKind::LongText,
            "yes_no" => QuestionKind::YesNo,
            _ => {
                return Err(refuse(format!(
                    "Question {} has an unsupported answer type.",
                    index + 1
                )));
            }
        };
        questions.push(RefereeQuestion {
            key: format!("q{}", index + 1),
            label,
            kind,
            required: item.required,
        });
    }

    let (org, by, at, questions) = (ctx.org_id, &ctx.user_id, now(), Json(questions));
    db::query!(
        "INSERT INTO reference_templates (org_id, questions, updated_by, updated_at) VALUES ({org}, {questions}, {by}, {at})
         ON CONFLICT (org_id) DO UPDATE SET questions = EXCLUDED.questions, updated_by = EXCLUDED.updated_by, updated_at = EXCLUDED.updated_at"
    )
    .insert()
    .await?;
    audit_org(ctx, "references.template_updated", "organisation", org).await
}

pub async fn reset_template(ctx: &OrgContext) -> laravel::Result<()> {
    if !matches!(ctx.role, OrgRole::Owner | OrgRole::Admin) {
        return Err(laravel::abort_with(
            403,
            "Only owners and admins can change the reference questions.",
        ));
    }
    let org = ctx.org_id;
    db::query!("DELETE FROM reference_templates WHERE org_id = {org}")
        .delete()
        .await?;
    audit_org(ctx, "references.template_reset", "organisation", org).await
}

// --- Recruiter requests -------------------------------------------------------------------

pub async fn request(ctx: &OrgContext, submission_id: Uuid) -> laravel::Result<()> {
    let (submission, role) = assert_submission_access(ctx, submission_id).await?;
    if submission.purged_at.is_some() {
        return Err(laravel::abort_with(409, "This application has been deleted."));
    }
    if !stage_allows_references(submission.status) {
        return Err(refuse(
            "References can be requested once the application reaches the interview stage.",
        ));
    }

    let (org, by, at) = (ctx.org_id, &ctx.user_id, now());
    let created: Option<Uuid> = db::query!(
        "INSERT INTO reference_requests (submission_id, org_id, requested_by, created_at) VALUES ({submission_id}, {org}, {by}, {at})
         ON CONFLICT (submission_id) DO NOTHING RETURNING id"
    )
    .scalar()
    .await?;
    let Some(request_id) = created else {
        return Err(laravel::abort_with(
            409,
            "References have already been requested for this application.",
        ));
    };
    audit_org(ctx, "references.requested", "reference_request", request_id).await?;

    if let Some(to) = candidate_email(&submission).await? {
        let org = Organisation::find(ctx.org_id).await?.ok_or_else(not_found)?;
        mail::send(mail::references::requested(
            &to,
            &OrgSender::of(&org),
            &role.title,
            &app_url(&format!("/applications/{submission_id}/referees")),
        ))
        .await?;
    }
    Ok(())
}

async fn candidate_email(submission: &Submission) -> laravel::Result<Option<String>> {
    let Some(account) = submission.candidate_account_id else {
        return Ok(None);
    };
    db::query!(
        "SELECT u.email FROM candidate_accounts c JOIN \"user\" u ON u.id = c.user_id
         WHERE c.id = {account} AND u.erased_at IS NULL"
    )
    .scalar()
    .await
}

async fn candidate_name(submission: &Submission) -> laravel::Result<String> {
    let Some(account) = submission.candidate_account_id else {
        return Ok("the candidate".into());
    };
    let name: Option<String> = db::query!(
        "SELECT u.name FROM candidate_accounts c JOIN \"user\" u ON u.id = c.user_id WHERE c.id = {account}"
    )
    .scalar()
    .await?;
    Ok(name.unwrap_or_else(|| "the candidate".into()))
}

// --- Candidate nominations ----------------------------------------------------------------

pub struct Nomination {
    pub name: String,
    pub relationship: String,
    pub organisation: String,
    pub email: String,
    pub phone: Option<String>,
    pub consent: bool,
}

#[derive(Serialize, Deserialize)]
struct Contact {
    email: String,
    phone: Option<String>,
}

/// The candidate's own application that references were requested for.
async fn owned_submission(ctx: &CandidateContext, submission_id: Uuid) -> laravel::Result<Submission> {
    let submission = Submission::find(submission_id)
        .await?
        .filter(|s| s.candidate_account_id == Some(ctx.candidate_account_id))
        .ok_or_else(|| laravel::abort_with(404, "Application not found."))?;
    let requested = db::query!("SELECT 1 FROM reference_requests WHERE submission_id = {submission_id}")
        .select_one()
        .await?
        .is_some();
    if !requested {
        return Err(laravel::abort_with(
            404,
            "References have not been requested for this application.",
        ));
    }
    Ok(submission)
}

pub async fn nominate(ctx: &CandidateContext, submission_id: Uuid, nomination: Nomination) -> laravel::Result<Uuid> {
    let submission = owned_submission(ctx, submission_id).await?;
    if submission.purged_at.is_some()
        || matches!(
            submission.status,
            SubmissionStatus::Withdrawn | SubmissionStatus::Declined
        )
    {
        return Err(refuse("This application is no longer active."));
    }
    if !nomination.consent {
        return Err(refuse(
            "Confirm that Recruvault may contact this referee about this application.",
        ));
    }
    let email = nomination.email.trim().to_lowercase();
    if domain_of(&email).is_none() {
        return Err(refuse("Enter a valid email address for the referee."));
    }
    let role = JobRequest::find(submission.request_id).await?.ok_or_else(not_found)?;
    if keys::active_vault("organisation", role.org_id).await?.is_none() {
        return Err(refuse("This organisation has not finished encryption setup."));
    }

    let others = active_referees(submission_id).await?;
    if others.len() as i64 >= MAX_ACTIVE_REFEREES {
        return Err(refuse(format!(
            "You can nominate up to {MAX_ACTIVE_REFEREES} referees."
        )));
    }
    let mut shared_with = Vec::new();
    for other in &others {
        if contact_of(other).await?.is_some_and(|c| c.email == email) {
            shared_with.push(other.id);
        }
    }
    let mut flags = integrity_flags(&email, &nomination.organisation, &ctx.user_email);
    if !shared_with.is_empty() {
        flags.push(SHARED_EMAIL.into());
    }

    // Sealed for the system: it sends the link and reminders, and nothing opens it for the org...
    let contact = serde_json::to_string(&Contact {
        email,
        phone: nomination.phone.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()),
    })?;
    let (contact_encrypted, contact_dek_id) = keys::encrypt_field(&contact, &WrapSpec::Legacy).await?;
    let questions = Json(questions_for(role.org_id).await?);
    let meta = RequestMeta::current();

    let referee_id = db::transaction(async |_| {
        let (org_id, account, at) = (role.org_id, ctx.candidate_account_id, now());
        let token_id = laravel::str::uuid();
        let (_, token_hash) = referee_link_token(token_id);
        let (request_id, expires_at, purpose) = (role.id, at.checked_add(LINK_TTL).unwrap_or(at), TokenPurpose::RefereeLink);
        db::query!(
            "INSERT INTO access_tokens (id, request_id, token_hash, purpose, recipient_email, expires_at)
             VALUES ({token_id}, {request_id}, {token_hash}, {purpose}, {SEALED_RECIPIENT}, {expires_at})"
        )
        .insert()
        .await?;

        let (name, relationship, organisation) =
            (nomination.name.trim(), nomination.relationship.trim(), nomination.organisation.trim());
        let flags = Json(flags.clone());
        let referee_id: Uuid = db::query!(
            "INSERT INTO referees (submission_id, org_id, candidate_account_id, access_token_id, name, relationship, organisation,
               contact_encrypted, contact_dek_id, flags, questions, consent_notice_version, consented_at, created_at, updated_at)
             VALUES ({submission_id}, {org_id}, {account}, {token_id}, {name}, {relationship}, {organisation},
               {contact_encrypted}, {contact_dek_id}, {flags}, {questions}, {REFEREE_NOTICE_VERSION}, {at}, {at}, {at})
             RETURNING id"
        )
        .scalar()
        .await?
        .expect("inserted referee");

        let ip = &meta.ip;
        db::query!(
            "INSERT INTO consents (submission_id, type, notice_version, ip) VALUES ({submission_id}, 'referee', {REFEREE_NOTICE_VERSION}, {ip})"
        )
        .insert()
        .await?;
        for other in &shared_with {
            db::query!(
                "UPDATE referees SET flags = flags || jsonb_build_array({SHARED_EMAIL}::text), updated_at = {at}
                 WHERE id = {other} AND NOT jsonb_exists(flags, {SHARED_EMAIL})"
            )
            .update()
            .await?;
        }

        crate::jobs::DeliverRefereeLink { referee_id }.dispatch().await?;
        Ok(referee_id)
    })
    .await?;

    audit_candidate(ctx, "referee.nominated", referee_id, role.org_id).await?;
    Ok(referee_id)
}

/// Before the referee responds, the candidate may take the nomination back.
pub async fn withdraw(ctx: &CandidateContext, referee_id: Uuid) -> laravel::Result<()> {
    let referee = Referee::find(referee_id)
        .await?
        .filter(|r| r.candidate_account_id == Some(ctx.candidate_account_id))
        .ok_or_else(not_found)?;
    if !referee.is_pending() {
        return Err(laravel::abort_with(
            409,
            "This referee has already responded or been withdrawn.",
        ));
    }

    let at = now();
    db::transaction(async |_| {
        db::query!(
            "UPDATE referees SET status = 'withdrawn', withdrawn_at = {at}, updated_at = {at}, contact_encrypted = NULL
             WHERE id = {referee_id}"
        )
        .update()
        .await?;
        if let Some(dek) = referee.contact_dek_id {
            keys::shred_data_key(dek).await?;
        }
        if let Some(token) = referee.access_token_id {
            db::query!(
                "UPDATE access_tokens SET revoked_at = {at}, otp_hash = NULL WHERE id = {token} AND revoked_at IS NULL"
            )
            .update()
            .await?;
        }
        Ok(())
    })
    .await?;

    audit_candidate(ctx, "referee.withdrawn", referee_id, referee.org_id).await
}

async fn active_referees(submission_id: Uuid) -> laravel::Result<Vec<Referee>> {
    Referee::query()
        .filter(
            Referee::submission_id.eq(submission_id)
                & Referee::status.ne(RefereeStatus::Withdrawn)
                & Referee::purged_at.is_null(),
        )
        .order_by(Referee::created_at.asc())
        .get()
        .await
}

async fn contact_of(referee: &Referee) -> laravel::Result<Option<Contact>> {
    let (Some(encrypted), Some(dek)) = (&referee.contact_encrypted, referee.contact_dek_id) else {
        return Ok(None);
    };
    let raw = keys::decrypt_field(encrypted, dek, &KeyMaterial::default()).await?;
    Ok(Some(serde_json::from_str(&raw)?))
}

pub async fn candidate_view(ctx: &CandidateContext, submission_id: Uuid) -> laravel::Result<Value> {
    let submission = owned_submission(ctx, submission_id).await?;
    let role = JobRequest::find(submission.request_id).await?.ok_or_else(not_found)?;
    let org = Organisation::find(role.org_id).await?.ok_or_else(not_found)?;
    let referees = active_or_all(submission_id).await?;
    let tokens = tokens_for(&referees).await?;

    let referees: Vec<Value> = referees
        .iter()
        .map(|r| {
            json!({
                "id": r.id, "name": r.name, "relationship": r.relationship, "organisation": r.organisation,
                "status": effective_status(r, r.access_token_id.and_then(|t| tokens.get(&t))),
                "nominatedAt": r.created_at, "canWithdraw": r.is_pending(),
            })
        })
        .collect();

    Ok(json!({
        "submissionId": submission.id,
        "roleTitle": role.title,
        "orgName": org.name,
        "active": !matches!(submission.status, SubmissionStatus::Withdrawn | SubmissionStatus::Declined) && submission.purged_at.is_none(),
        "maxReferees": MAX_ACTIVE_REFEREES,
        "referees": referees,
    }))
}

async fn active_or_all(submission_id: Uuid) -> laravel::Result<Vec<Referee>> {
    Referee::query()
        .filter(Referee::submission_id.eq(submission_id))
        .order_by(Referee::created_at.asc())
        .get()
        .await
}

// --- Integrity signals --------------------------------------------------------------------

pub const WEBMAIL_FOR_EMPLOYER: &str = "webmail_for_employer";
pub const SHARED_EMAIL: &str = "shared_email";
pub const CANDIDATE_EMAIL: &str = "candidate_email";

/// Explanatory only: a person still decides what, if anything, to follow up.
pub fn integrity_flags(email: &str, organisation: &str, candidate_email: &str) -> Vec<String> {
    let mut flags = Vec::new();
    if email_domains::is_webmail(email) && email_domains::looks_corporate(organisation) {
        flags.push(WEBMAIL_FOR_EMPLOYER.into());
    }
    if email.eq_ignore_ascii_case(candidate_email.trim()) {
        flags.push(CANDIDATE_EMAIL.into());
    }
    flags
}

pub fn flag_message(flag: &str) -> &'static str {
    match flag {
        WEBMAIL_FOR_EMPLOYER => {
            "Worth checking: this referee uses a free webmail address, but the organisation they named looks like an employer."
        }
        SHARED_EMAIL => "Worth checking: another referee for this application uses the same email address.",
        CANDIDATE_EMAIL => "Worth checking: this referee's email address is the candidate's own.",
        _ => "Worth checking.",
    }
}

// --- Status -------------------------------------------------------------------------------

async fn tokens_for(referees: &[Referee]) -> laravel::Result<HashMap<Uuid, AccessToken>> {
    let ids: Vec<Uuid> = referees.iter().filter_map(|r| r.access_token_id).collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(AccessToken::query()
        .filter(AccessToken::id.is_in(ids))
        .get()
        .await?
        .into_iter()
        .map(|t| (t.id, t))
        .collect())
}

/// requested, opened, verified, responded, declined, withdrawn, or expired.
pub fn effective_status(referee: &Referee, token: Option<&AccessToken>) -> &'static str {
    let lapsed = token.is_none_or(|t| t.expires_at < now());
    match referee.status {
        _ if referee.is_pending() && lapsed => "expired",
        RefereeStatus::Requested => "requested",
        RefereeStatus::Opened => "opened",
        RefereeStatus::Verified => "verified",
        RefereeStatus::Responded => "responded",
        RefereeStatus::Declined => "declined",
        RefereeStatus::Withdrawn => "withdrawn",
    }
}

// --- What the organisation sees -----------------------------------------------------------

/// Name, relationship, organisation, status, flags and (with the organisation's key) answers.
/// Contact details are never part of this shape, on the page or in the API.
pub async fn recruiter_view(ctx: &OrgContext, submission_id: Uuid, material: &KeyMaterial) -> laravel::Result<Value> {
    let (submission, _) = assert_submission_access(ctx, submission_id).await?;
    let requested = db::query!("SELECT id, created_at FROM reference_requests WHERE submission_id = {submission_id}")
        .select_one()
        .await?;
    let referees = active_or_all(submission_id).await?;
    let tokens = tokens_for(&referees).await?;

    let mut list = Vec::new();
    for referee in &referees {
        let responses = match (&referee.response_encrypted, referee.response_dek_id) {
            (Some(encrypted), Some(dek)) => {
                let raw = keys::decrypt_field(encrypted, dek, material).await?;
                let answers: HashMap<String, String> = serde_json::from_str(&raw)?;
                Some(
                    referee
                        .questions
                        .0
                        .iter()
                        .map(|q| json!({ "key": q.key, "label": q.label, "answer": answers.get(&q.key) }))
                        .collect::<Vec<_>>(),
                )
            }
            _ => None,
        };
        list.push(json!({
            "id": referee.id, "name": referee.name, "relationship": referee.relationship, "organisation": referee.organisation,
            "status": effective_status(referee, referee.access_token_id.and_then(|t| tokens.get(&t))),
            "flags": referee.flags.0.iter().map(|f| flag_message(f)).collect::<Vec<_>>(),
            "nominatedAt": referee.created_at, "openedAt": referee.opened_at, "verifiedAt": referee.verified_at,
            "respondedAt": referee.responded_at, "declinedAt": referee.declined_at, "withdrawnAt": referee.withdrawn_at,
            "remindersSent": referee.reminders_sent, "purged": referee.purged_at.is_some(),
            "responses": responses,
        }));
    }

    let (requested_id, requested_at) = match &requested {
        Some(row) => (
            Some(row.try_get::<Uuid>("id")?),
            Some(row.try_get::<Timestamp>("created_at")?),
        ),
        None => (None, None),
    };
    Ok(json!({
        "submissionId": submission_id,
        "requested": requested_id.is_some(),
        "requestedAt": requested_at,
        "stageAllowsRequest": stage_allows_references(submission.status) && submission.purged_at.is_none(),
        "referees": list,
        "audit": audit_trail(ctx.org_id, requested_id, &referees).await?,
    }))
}

async fn audit_trail(org_id: Uuid, request_id: Option<Uuid>, referees: &[Referee]) -> laravel::Result<Vec<Value>> {
    let mut targets: Vec<String> = referees.iter().map(|r| r.id.to_string()).collect();
    targets.extend(request_id.map(|id| id.to_string()));
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    db::query!(
        "SELECT action, actor_type, created_at FROM audit_events
         WHERE org_id = {org_id} AND target_type IN ('reference_request', 'referee') AND target_id IN ({...targets})
         ORDER BY seq DESC LIMIT 100"
    )
    .select()
    .await?
    .iter()
    .map(|row| {
        Ok(json!({
            "action": row.try_get::<String>("action")?,
            "actorType": row.try_get::<String>("actor_type")?,
            "at": row.try_get::<Timestamp>("created_at")?,
        }))
    })
    .collect()
}

// --- Delivery and reminders ---------------------------------------------------------------

struct Outbound {
    referee: Referee,
    token: AccessToken,
    contact: Contact,
    org: Organisation,
    role_title: String,
    candidate: String,
}

/// Everything needed to email a referee whose link is still open, or `None` to send nothing.
async fn outbound(referee_id: Uuid) -> laravel::Result<Option<Outbound>> {
    let Some(referee) = Referee::find(referee_id)
        .await?
        .filter(|r| r.is_pending() && r.purged_at.is_none())
    else {
        return Ok(None);
    };
    let Some(token) = (match referee.access_token_id {
        Some(id) => AccessToken::find(id).await?,
        None => None,
    }) else {
        return Ok(None);
    };
    if crate::domain::links::check_open(&token).is_err() {
        return Ok(None);
    }
    let Some(contact) = contact_of(&referee).await? else {
        return Ok(None);
    };
    let submission = Submission::find(referee.submission_id).await?.ok_or_else(not_found)?;
    let role = JobRequest::find(submission.request_id).await?.ok_or_else(not_found)?;
    let org = Organisation::find(referee.org_id).await?.ok_or_else(not_found)?;
    let candidate = candidate_name(&submission).await?;

    Ok(Some(Outbound {
        referee,
        token,
        contact,
        org,
        role_title: role.title,
        candidate,
    }))
}

fn link(token_id: Uuid) -> String {
    let (raw, _) = referee_link_token(token_id);
    app_url(&format!("/ref/{raw}"))
}

pub async fn deliver_link(referee_id: Uuid) -> laravel::Result<()> {
    let Some(out) = outbound(referee_id).await? else {
        return Ok(());
    };
    mail::send(mail::references::referee_request(
        &out.contact.email,
        &OrgSender::of(&out.org),
        &out.candidate,
        &out.role_title,
        &link(out.token.id),
        out.token.expires_at,
    ))
    .await?;
    audit_system(out.org.id, "referee.link_sent", out.referee.id).await
}

/// Referees still waiting whose next reminder is due, with the reminder count they're at.
pub async fn due_reminders() -> laravel::Result<Vec<(Uuid, i32)>> {
    let at = now();
    let (first, second) = (
        at.checked_sub(REMINDER_AFTER[0]).unwrap_or(at),
        at.checked_sub(REMINDER_AFTER[1]).unwrap_or(at),
    );
    db::query!(
        "SELECT r.id, r.reminders_sent FROM referees r JOIN access_tokens t ON t.id = r.access_token_id
         WHERE r.status IN ('requested', 'opened', 'verified') AND r.purged_at IS NULL
           AND t.consumed_at IS NULL AND t.revoked_at IS NULL AND t.expires_at > {at}
           AND ((r.reminders_sent = 0 AND r.created_at <= {first}) OR (r.reminders_sent = 1 AND r.created_at <= {second}))"
    )
    .select()
    .await?
    .iter()
    .map(|row| Ok((row.try_get("id")?, row.try_get("reminders_sent")?)))
    .collect()
}

/// Sends reminder number `sent + 1`, claiming it first so a repeated run never sends twice.
pub async fn send_reminder(referee_id: Uuid, sent: i32) -> laravel::Result<()> {
    let Some(out) = outbound(referee_id).await? else {
        return Ok(());
    };
    let at = now();
    let claimed = db::query!(
        "UPDATE referees SET reminders_sent = reminders_sent + 1, last_reminded_at = {at}, updated_at = {at}
         WHERE id = {referee_id} AND reminders_sent = {sent} AND reminders_sent < 2"
    )
    .update()
    .await?;
    if claimed == 0 {
        return Ok(());
    }

    mail::send(mail::references::referee_reminder(
        &out.contact.email,
        &OrgSender::of(&out.org),
        &out.candidate,
        &out.role_title,
        &link(out.token.id),
        out.token.expires_at,
    ))
    .await?;
    audit_system(out.org.id, "referee.reminder_sent", referee_id).await
}

// --- The referee's side -------------------------------------------------------------------

pub async fn find_by_token(token_id: Uuid) -> laravel::Result<Option<Referee>> {
    Referee::query()
        .filter(Referee::access_token_id.eq(token_id) & Referee::purged_at.is_null())
        .first()
        .await
}

pub struct RefereePage {
    pub referee: Referee,
    pub candidate: String,
    pub role_title: String,
    pub org: Organisation,
}

pub async fn page(referee: Referee) -> laravel::Result<RefereePage> {
    let submission = Submission::find(referee.submission_id).await?.ok_or_else(not_found)?;
    let role = JobRequest::find(submission.request_id).await?.ok_or_else(not_found)?;
    let org = Organisation::find(referee.org_id).await?.ok_or_else(not_found)?;
    Ok(RefereePage {
        candidate: candidate_name(&submission).await?,
        role_title: role.title,
        org,
        referee,
    })
}

pub async fn referee_email(referee: &Referee) -> laravel::Result<String> {
    contact_of(referee)
        .await?
        .map(|c| c.email)
        .ok_or_else(|| refuse("This link is no longer active."))
}

pub async fn mark_opened(referee: &Referee) -> laravel::Result<()> {
    let (id, at) = (referee.id, now());
    let updated = db::query!(
        "UPDATE referees SET status = 'opened', opened_at = {at}, updated_at = {at} WHERE id = {id} AND status = 'requested'"
    )
    .update()
    .await?;
    if updated > 0 {
        audit_referee(referee, "referee.opened").await?;
    }
    Ok(())
}

pub async fn mark_verified(referee: &Referee) -> laravel::Result<()> {
    let (id, at) = (referee.id, now());
    db::query!(
        "UPDATE referees SET status = 'verified', verified_at = {at}, updated_at = {at}
         WHERE id = {id} AND status IN ('requested', 'opened')"
    )
    .update()
    .await?;
    audit_referee(referee, "referee.verified").await
}

/// Seals the answers to the organisation and closes the link in one transaction.
pub async fn submit(referee: &Referee, token: &AccessToken, answers: &HashMap<String, String>) -> laravel::Result<()> {
    let mut clean = HashMap::new();
    for question in &referee.questions.0 {
        let answer = answers
            .get(&question.key)
            .map(|a| a.trim().to_owned())
            .unwrap_or_default();
        if answer.is_empty() {
            if question.required {
                return Err(refuse(format!("\"{}\" needs an answer.", question.label)));
            }
            continue;
        }
        if answer.chars().count() > MAX_ANSWER_CHARS {
            return Err(refuse(format!(
                "\"{}\" must be {MAX_ANSWER_CHARS} characters or fewer.",
                question.label
            )));
        }
        if question.kind == QuestionKind::YesNo && !matches!(answer.as_str(), "yes" | "no" | "unsure") {
            return Err(refuse(format!("Choose an answer for \"{}\".", question.label)));
        }
        clean.insert(question.key.clone(), answer);
    }

    let vault = keys::active_vault("organisation", referee.org_id)
        .await?
        .ok_or_else(|| refuse("This organisation has not finished encryption setup."))?;
    let payload = serde_json::to_string(&clean)?;

    let closed = db::transaction(async |_| {
        let (token_id, at, id) = (token.id, now(), referee.id);
        let consumed =
            db::query!("UPDATE access_tokens SET consumed_at = {at} WHERE id = {token_id} AND consumed_at IS NULL")
                .update()
                .await?;
        if consumed == 0 {
            return Ok(false);
        }
        let (dek_id, dek) = keys::create_data_key(&WrapSpec::Sealed {
            recipient_public_key: vault.public_key.clone(),
            owner_type: "organisation".into(),
            owner_id: referee.org_id,
            purpose: "referee_response".into(),
            key_version: vault.version,
        })
        .await?;
        let encrypted = keys::encrypt_field_with_key(&payload, &dek)?;
        db::query!(
            "UPDATE referees SET status = 'responded', responded_at = {at}, updated_at = {at},
               response_encrypted = {encrypted}, response_dek_id = {dek_id}
             WHERE id = {id}"
        )
        .update()
        .await?;
        Ok(true)
    })
    .await?;
    if !closed {
        return Err(refuse("This reference has already been completed."));
    }
    audit_referee(referee, "referee.responded").await
}

pub async fn decline(referee: &Referee, token: &AccessToken) -> laravel::Result<()> {
    let closed = db::transaction(async |_| {
        let (token_id, at, id) = (token.id, now(), referee.id);
        let consumed =
            db::query!("UPDATE access_tokens SET consumed_at = {at} WHERE id = {token_id} AND consumed_at IS NULL")
                .update()
                .await?;
        if consumed == 0 {
            return Ok(false);
        }
        db::query!("UPDATE referees SET status = 'declined', declined_at = {at}, updated_at = {at} WHERE id = {id}")
            .update()
            .await?;
        Ok(true)
    })
    .await?;
    if !closed {
        return Err(refuse("This reference has already been completed."));
    }
    audit_referee(referee, "referee.declined").await
}

// --- Retention ----------------------------------------------------------------------------

/// Crypto-shreds a submission's referees inside the caller's purge transaction: answers and
/// contact keys are destroyed, names redacted, links closed. Returns the link IDs so the caller
/// can scrub their network data from the audit trail.
pub async fn purge_for_submission(submission_id: Uuid) -> laravel::Result<Vec<Uuid>> {
    let rows = db::query!(
        "SELECT id, access_token_id, contact_dek_id, response_dek_id FROM referees
         WHERE submission_id = {submission_id} AND purged_at IS NULL FOR UPDATE"
    )
    .select()
    .await?;

    let (at, mut tokens) = (now(), Vec::new());
    for row in &rows {
        for column in ["contact_dek_id", "response_dek_id"] {
            if let Some(dek) = row.try_get::<Option<Uuid>>(column)? {
                keys::shred_data_key(dek).await?;
            }
        }
        if let Some(token) = row.try_get::<Option<Uuid>>("access_token_id")? {
            db::query!(
                "UPDATE access_tokens SET recipient_email = {REDACTED}, recipient_phone = NULL, otp_hash = NULL,
                   revoked_at = coalesce(revoked_at, {at}) WHERE id = {token}"
            )
            .update()
            .await?;
            tokens.push(token);
        }
        let id: Uuid = row.try_get("id")?;
        db::query!(
            "UPDATE referees SET name = {REDACTED}, relationship = {REDACTED}, organisation = {REDACTED},
               contact_encrypted = NULL, response_encrypted = NULL, purged_at = {at}, updated_at = {at}
             WHERE id = {id}"
        )
        .update()
        .await?;
    }
    Ok(tokens)
}

// --- Audit --------------------------------------------------------------------------------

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

async fn audit_candidate(ctx: &CandidateContext, action: &str, referee_id: Uuid, org_id: Uuid) -> laravel::Result<()> {
    let actor = ctx.candidate_account_id.to_string();
    audit::record(
        Entry::new(
            ActorType::Candidate,
            Some(&actor),
            action,
            "referee",
            Some(&referee_id.to_string()),
        )
        .org(org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

async fn audit_referee(referee: &Referee, action: &str) -> laravel::Result<()> {
    let actor = referee.access_token_id.map(|id| id.to_string());
    audit::record(
        Entry::new(
            ActorType::LinkResponder,
            actor.as_deref(),
            action,
            "referee",
            Some(&referee.id.to_string()),
        )
        .org(referee.org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

async fn audit_system(org_id: Uuid, action: &str, referee_id: Uuid) -> laravel::Result<()> {
    audit::record(
        Entry::new(
            ActorType::System,
            None,
            action,
            "referee",
            Some(&referee_id.to_string()),
        )
        .org(org_id),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_interview_or_later_allows_references() {
        assert!(!stage_allows_references(SubmissionStatus::Received));
        assert!(!stage_allows_references(SubmissionStatus::Shortlisted));
        assert!(stage_allows_references(SubmissionStatus::Interview));
        assert!(stage_allows_references(SubmissionStatus::Placed));
    }

    #[test]
    fn flags_webmail_for_an_employer_but_not_a_personal_connection() {
        assert_eq!(
            integrity_flags("boss@gmail.com", "Department of Defence", "me@example.com"),
            vec![WEBMAIL_FOR_EMPLOYER.to_owned()]
        );
        assert!(integrity_flags("friend@gmail.com", "Self-employed", "me@example.com").is_empty());
        assert!(integrity_flags("boss@defence.gov.au", "Department of Defence", "me@example.com").is_empty());
        assert!(flag_message(SHARED_EMAIL).starts_with("Worth checking"));
    }
}
