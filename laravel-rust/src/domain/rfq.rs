//! BuyICT (DMP2 Module 1) RFQ responses: closing times in Canberra time, the per-seller candidate
//! cap, selection-criteria responses with a named human sign-off, the organisation's answer
//! library, and the DMP2 pricing-transparency pack. Response text is encrypted with the
//! organisation's key; money is integer cents.

use std::collections::{HashMap, HashSet};

use laravel::db::{self, Json};
use laravel::str::Uuid;
use laravel::time::{Timestamp, civil};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::access::guards::{OrgContext, UnlockedVault};
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::crypto::keys::{self, KeyMaterial, WrapSpec};
use crate::domain::review::{assert_submission_access, can_manage_request};
use crate::http::RequestMeta;
use crate::models::{ActorType, JobRequest, RfqCriterion, RfqDetail, RfqPricing, RfqResponse, Submission};

/// BuyICT closes at 11:59pm Canberra time, which follows Sydney's daylight saving rules.
pub const CANBERRA: &str = "Australia/Sydney";
pub const DEFAULT_CLOSING_TIME: &str = "23:59";
pub const APS_LEVELS: [&str; 11] = [
    "APS1", "APS2", "APS3", "APS4", "APS5", "APS6", "EL1", "EL2", "SES1", "SES2", "SES3",
];
/// Stages that put a candidate in front of the buyer, so they use one of the seller's slots.
pub const SUBMITTED_STAGES: [&str; 5] = ["shortlisted", "interview", "offer", "accepted", "placed"];
const MAX_CRITERIA: usize = 12;
const MAX_RESPONSE_CHARS: usize = 20_000;
const MAX_CENTS: i64 = 100_000_000;
const RESPONSE_PURPOSE: &str = "rfq_response";
const ANSWER_PURPOSE: &str = "rfq_answer";

fn invalid(message: impl Into<String>) -> laravel::Error {
    laravel::abort_with(422, message.into())
}

fn now() -> Timestamp {
    laravel::now().into()
}

fn blank(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

// --- Closing time ---------------------------------------------------------------------------

/// A Canberra wall-clock date and optional `HH:MM` (11:59pm when blank) as a UTC instant.
pub fn closes_at_from_canberra(date: &str, time: Option<&str>) -> laravel::Result<Timestamp> {
    let date: civil::Date = date
        .trim()
        .parse()
        .map_err(|_| invalid("Enter the closing date as YYYY-MM-DD."))?;
    let time = time
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or(DEFAULT_CLOSING_TIME);
    let time: civil::Time = time
        .parse()
        .map_err(|_| invalid("Enter the closing time as HH:MM (24-hour)."))?;

    Ok(date.to_datetime(time).in_tz(CANBERRA)?.timestamp())
}

/// The closing instant as Canberra wall-clock parts, for pre-filling the date and time inputs.
pub fn canberra_parts(at: Timestamp) -> laravel::Result<(String, String)> {
    let local = at.in_tz(CANBERRA)?;
    Ok((
        local.strftime("%Y-%m-%d").to_string(),
        local.strftime("%H:%M").to_string(),
    ))
}

/// "11:59pm AEDT, 9 Dec".
pub fn canberra_label(at: Timestamp) -> laravel::Result<String> {
    Ok(at.in_tz(CANBERRA)?.strftime("%-I:%M%P %Z, %-d %b").to_string())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Countdown {
    pub closes_at: Timestamp,
    /// "Closes in 2d 4h", or "Closed".
    pub label: String,
    /// "11:59pm AEDT, 9 Dec".
    pub closes_label: String,
    /// `ok`, `soon` (under 48 hours), `urgent` (under 24 hours), or `closed`.
    pub urgency: &'static str,
    /// Words that carry the urgency for people who can't rely on colour.
    pub urgency_label: &'static str,
}

pub fn countdown(closes_at: Timestamp, now: Timestamp) -> laravel::Result<Countdown> {
    let seconds = closes_at.as_second() - now.as_second();
    let (days, hours, minutes) = (seconds / 86_400, seconds % 86_400 / 3_600, seconds % 3_600 / 60);
    let label = match seconds {
        s if s <= 0 => "Closed".to_owned(),
        _ if days > 0 => format!("Closes in {days}d {hours}h"),
        _ if hours > 0 => format!("Closes in {hours}h {minutes}m"),
        _ => format!("Closes in {}m", minutes.max(1)),
    };
    let (urgency, urgency_label) = match seconds {
        s if s <= 0 => ("closed", "Closed"),
        s if s < 24 * 3_600 => ("urgent", "Under 24 hours"),
        s if s < 48 * 3_600 => ("soon", "Under 48 hours"),
        _ => ("ok", "On track"),
    };

    Ok(Countdown {
        closes_at,
        label,
        closes_label: canberra_label(closes_at)?,
        urgency,
        urgency_label,
    })
}

// --- RFQ details ----------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriterionInput {
    pub id: Option<Uuid>,
    #[serde(default)]
    pub text: String,
    pub word_limit: Option<i32>,
}

/// RFQ details as they arrive from the role form or the API. A closing time comes either as a
/// UTC instant (`closes_at`) or as a Canberra date and time.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RfqInput {
    #[serde(default = "yes")]
    pub is_rfq: bool,
    pub buyer_agency: Option<String>,
    pub closes_at: Option<Timestamp>,
    pub closes_on: Option<String>,
    pub closes_time: Option<String>,
    pub max_candidates: Option<i32>,
    pub aps_level: Option<String>,
    pub clearance: Option<String>,
    pub hours_term: Option<String>,
    #[serde(default)]
    pub criteria: Vec<CriterionInput>,
}

fn yes() -> bool {
    true
}

/// Checked RFQ details, ready to store.
#[derive(Clone, Debug, PartialEq)]
pub struct RfqDetails {
    pub is_rfq: bool,
    pub buyer_agency: Option<String>,
    pub closes_at: Option<Timestamp>,
    pub max_candidates: i32,
    pub aps_level: Option<String>,
    pub clearance: Option<String>,
    pub hours_term: Option<String>,
    pub criteria: Vec<RfqCriterion>,
}

impl RfqDetails {
    pub fn parse(input: RfqInput) -> laravel::Result<Self> {
        let closes_at = match (input.closes_at, blank(input.closes_on)) {
            (Some(at), _) => Some(at),
            (None, Some(date)) => Some(closes_at_from_canberra(&date, input.closes_time.as_deref())?),
            (None, None) => None,
        };
        let max_candidates = input.max_candidates.unwrap_or(1);
        if !(1..=20).contains(&max_candidates) {
            return Err(invalid("Candidates per seller must be between 1 and 20."));
        }
        let aps_level = blank(input.aps_level).map(|level| level.to_uppercase().replace(' ', ""));
        if aps_level.as_deref().is_some_and(|level| !APS_LEVELS.contains(&level)) {
            return Err(invalid(
                "Choose an APS level from APS1 to APS6, EL1, EL2, or SES1 to SES3.",
            ));
        }
        let too_long = |value: &Option<String>, max: usize| value.as_deref().is_some_and(|v| v.chars().count() > max);
        let (buyer_agency, clearance, hours_term) = (
            blank(input.buyer_agency),
            blank(input.clearance),
            blank(input.hours_term),
        );
        if too_long(&buyer_agency, 200) || too_long(&clearance, 120) || too_long(&hours_term, 500) {
            return Err(invalid("Agency, clearance, or hours and term is too long."));
        }

        let criteria: Vec<RfqCriterion> = input
            .criteria
            .into_iter()
            .filter(|c| !c.text.trim().is_empty())
            .map(|c| RfqCriterion {
                id: c.id.unwrap_or_else(laravel::str::uuid),
                text: c.text.trim().to_owned(),
                word_limit: c.word_limit.filter(|limit| *limit > 0),
            })
            .collect();
        if criteria.len() > MAX_CRITERIA {
            return Err(invalid(format!("An RFQ can have up to {MAX_CRITERIA} criteria.")));
        }
        if criteria.iter().any(|c| c.text.chars().count() > 2_000) {
            return Err(invalid("Each criterion must be 2,000 characters or fewer."));
        }
        if criteria.iter().any(|c| c.word_limit.is_some_and(|limit| limit > 5_000)) {
            return Err(invalid("Word limits must be 5,000 or fewer."));
        }
        let unique: HashSet<Uuid> = criteria.iter().map(|c| c.id).collect();
        if unique.len() != criteria.len() {
            return Err(invalid("Each criterion needs its own ID."));
        }

        Ok(Self {
            is_rfq: input.is_rfq,
            buyer_agency,
            closes_at,
            max_candidates,
            aps_level,
            clearance,
            hours_term,
            criteria,
        })
    }
}

async fn managed_request(ctx: &OrgContext, request_id: Uuid) -> laravel::Result<JobRequest> {
    JobRequest::find(request_id)
        .await?
        .filter(|r| r.org_id == ctx.org_id && can_manage_request(ctx, &r.created_by))
        .ok_or_else(|| laravel::abort_with(404, "Request not found."))
}

pub async fn find(ctx: &OrgContext, request_id: Uuid) -> laravel::Result<Option<RfqDetail>> {
    Ok(RfqDetail::find(request_id).await?.filter(|d| d.org_id == ctx.org_id))
}

/// Creates or replaces a role's RFQ details. Needs a role the caller manages.
pub async fn save(ctx: &OrgContext, request_id: Uuid, details: RfqDetails) -> laravel::Result<()> {
    managed_request(ctx, request_id).await?;
    let org = ctx.org_id;
    let criteria = Json(details.criteria);
    let at = now();
    let RfqDetails {
        is_rfq,
        buyer_agency,
        closes_at,
        max_candidates,
        aps_level,
        clearance,
        hours_term,
        ..
    } = details;

    db::query!(
        "INSERT INTO rfq_details (request_id, org_id, is_rfq, buyer_agency, closes_at, max_candidates, aps_level, clearance, hours_term, criteria)
         VALUES ({request_id}, {org}, {is_rfq}, {buyer_agency}, {closes_at}, {max_candidates}, {aps_level}, {clearance}, {hours_term}, {criteria})
         ON CONFLICT (request_id) DO UPDATE SET is_rfq = EXCLUDED.is_rfq, buyer_agency = EXCLUDED.buyer_agency,
           closes_at = EXCLUDED.closes_at, max_candidates = EXCLUDED.max_candidates, aps_level = EXCLUDED.aps_level,
           clearance = EXCLUDED.clearance, hours_term = EXCLUDED.hours_term, criteria = EXCLUDED.criteria, updated_at = {at}"
    )
    .insert()
    .await?;

    audit_org(ctx, "rfq.updated", "request", request_id).await
}

/// The RFQ as the role page, dashboard, and API show it.
pub fn present(detail: &RfqDetail, slots_used: i64) -> laravel::Result<Value> {
    let local = detail.closes_at.map(canberra_parts).transpose()?;
    Ok(json!({
        "isRfq": detail.is_rfq,
        "buyerAgency": detail.buyer_agency,
        "closesAt": detail.closes_at,
        "closesOn": local.as_ref().map(|(date, _)| date),
        "closesTime": local.as_ref().map(|(_, time)| time),
        "countdown": detail.closes_at.map(|at| countdown(at, now())).transpose()?,
        "maxCandidates": detail.max_candidates,
        "slotsUsed": slots_used,
        "apsLevel": detail.aps_level,
        "clearance": detail.clearance,
        "hoursTerm": detail.hours_term,
        "criteria": detail.criteria.0,
    }))
}

// --- Seller cap -----------------------------------------------------------------------------

pub async fn slots_used(request_id: Uuid) -> laravel::Result<i64> {
    let stages = SUBMITTED_STAGES;
    Ok(db::query!(
        "SELECT count(*) FROM submissions WHERE request_id = {request_id} AND purged_at IS NULL AND status IN ({...stages})"
    )
    .scalar()
    .await?
    .unwrap_or(0))
}

/// Refuses a move into a buyer-facing stage once the RFQ's per-seller cap is reached. Call
/// inside the transaction that writes the stage, so concurrent moves can't both take the last slot.
pub async fn assert_slot_available(request_id: Uuid, submission_id: Uuid, status: &str) -> laravel::Result<()> {
    if !SUBMITTED_STAGES.contains(&status) {
        return Ok(());
    }
    let Some(detail) = RfqDetail::find(request_id).await?.filter(|d| d.is_rfq) else {
        return Ok(());
    };

    let lock = format!("rfq-cap:{request_id}");
    db::query!("SELECT pg_advisory_xact_lock(hashtext({lock}))")
        .statement()
        .await?;
    let stages = SUBMITTED_STAGES;
    let others: i64 = db::query!(
        "SELECT count(*) FROM submissions WHERE request_id = {request_id} AND id <> {submission_id}
           AND purged_at IS NULL AND status IN ({...stages})"
    )
    .scalar()
    .await?
    .unwrap_or(0);

    let cap = i64::from(detail.max_candidates);
    if others >= cap {
        return Err(laravel::abort_with(
            409,
            format!(
                "This RFQ allows {cap} candidate{} per seller and {others} of {cap} slots are used. Move another candidate out of the submitted stages first.",
                if cap == 1 { "" } else { "s" }
            ),
        ));
    }
    Ok(())
}

// --- Criteria responses ---------------------------------------------------------------------

pub fn word_count(text: &str) -> i32 {
    text.split_whitespace().count() as i32
}

fn org_wrap(ctx: &OrgContext, vault: &UnlockedVault, purpose: &str) -> WrapSpec {
    WrapSpec::Crk {
        crk: vault.crk.clone(),
        owner_type: "organisation".into(),
        owner_id: ctx.org_id,
        purpose: purpose.into(),
        key_version: vault.vault_version,
    }
}

/// The submission and RFQ behind a response workspace, when the caller may read it.
pub async fn submission_rfq(
    ctx: &OrgContext,
    submission_id: Uuid,
) -> laravel::Result<(Submission, JobRequest, RfqDetail)> {
    let (submission, request) = assert_submission_access(ctx, submission_id).await?;
    let detail = find(ctx, request.id)
        .await?
        .filter(|d| d.is_rfq)
        .ok_or_else(|| laravel::abort_with(404, "This role is not an RFQ."))?;
    Ok((submission, request, detail))
}

/// Writing needs the role-management permission on a role the caller manages, never only a share.
async fn writable_submission_rfq(
    ctx: &OrgContext,
    submission_id: Uuid,
) -> laravel::Result<(Submission, JobRequest, RfqDetail)> {
    let found = submission_rfq(ctx, submission_id).await?;
    if !ctx.can(Permission::RequestsCreate) || !can_manage_request(ctx, &found.1.created_by) {
        return Err(laravel::abort_with(403, "Your role cannot edit RFQ responses."));
    }
    if found.0.purged_at.is_some() {
        return Err(laravel::abort_with(409, "This application has been deleted."));
    }
    Ok(found)
}

fn criterion(detail: &RfqDetail, criterion_id: Uuid) -> laravel::Result<RfqCriterion> {
    detail
        .criteria
        .0
        .iter()
        .find(|c| c.id == criterion_id)
        .cloned()
        .ok_or_else(|| laravel::abort_with(404, "Criterion not found."))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Authorship {
    Human,
    AiAssisted,
}

impl Authorship {
    fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::AiAssisted => "ai_assisted",
        }
    }
}

/// Saves a response as a draft. Any edit, including to a signed-off response, returns it to
/// draft, so the final text is always the text a person signed off.
pub async fn save_response(
    ctx: &OrgContext,
    vault: &UnlockedVault,
    submission_id: Uuid,
    criterion_id: Uuid,
    body: &str,
    authorship: Authorship,
) -> laravel::Result<Uuid> {
    let (_, _, detail) = writable_submission_rfq(ctx, submission_id).await?;
    criterion(&detail, criterion_id)?;
    let body = body.trim();
    if body.is_empty() {
        return Err(invalid("Write a response before saving."));
    }
    if body.chars().count() > MAX_RESPONSE_CHARS {
        return Err(invalid("Responses must be 20,000 characters or fewer."));
    }

    let words = word_count(body);
    let (encrypted, dek_id) = keys::encrypt_field(body, &org_wrap(ctx, vault, RESPONSE_PURPOSE)).await?;
    let (org, by, kind, at) = (ctx.org_id, &ctx.user_id, authorship.as_str(), now());
    let previous: Option<Uuid> = db::query!(
        "SELECT dek_id FROM rfq_responses WHERE submission_id = {submission_id} AND criterion_id = {criterion_id}"
    )
    .scalar()
    .await?;

    let id: Uuid = db::query!(
        "INSERT INTO rfq_responses (org_id, submission_id, criterion_id, body_encrypted, dek_id, word_count, authorship, state, updated_by)
         VALUES ({org}, {submission_id}, {criterion_id}, {encrypted}, {dek_id}, {words}, {kind}, 'draft', {by})
         ON CONFLICT (submission_id, criterion_id) DO UPDATE SET body_encrypted = EXCLUDED.body_encrypted,
           dek_id = EXCLUDED.dek_id, word_count = EXCLUDED.word_count, authorship = EXCLUDED.authorship, state = 'draft',
           signed_off_by = NULL, signed_off_name = NULL, signed_off_at = NULL, updated_by = EXCLUDED.updated_by, updated_at = {at}
         RETURNING id"
    )
    .scalar()
    .await?
    .expect("upserted response");
    if let Some(old) = previous {
        keys::shred_data_key(old).await?;
    }

    audit_org(ctx, "rfq_response.saved", "rfq_response", id).await?;
    Ok(id)
}

/// Marks a response final under a named person's sign-off. The response must be within its word
/// limit; AI-assisted text is held to the same rule as human text.
pub async fn sign_off(
    ctx: &OrgContext,
    submission_id: Uuid,
    criterion_id: Uuid,
    signer_name: &str,
) -> laravel::Result<()> {
    let (_, _, detail) = writable_submission_rfq(ctx, submission_id).await?;
    let criterion = criterion(&detail, criterion_id)?;
    let signer_name = signer_name.trim();
    if signer_name.chars().count() < 2 || signer_name.chars().count() > 120 {
        return Err(invalid("Type your full name to sign off."));
    }
    let response = RfqResponse::query()
        .filter(RfqResponse::submission_id.eq(submission_id) & RfqResponse::criterion_id.eq(criterion_id))
        .first()
        .await?
        .ok_or_else(|| laravel::abort_with(409, "Save a response before signing it off."))?;
    if let Some(limit) = criterion.word_limit
        && response.word_count > limit
    {
        return Err(laravel::abort_with(
            409,
            format!("This response has {} words; the limit is {limit}.", response.word_count),
        ));
    }

    let (id, by, at) = (response.id, &ctx.user_id, now());
    db::query!(
        "UPDATE rfq_responses SET state = 'final', signed_off_by = {by}, signed_off_name = {signer_name}, signed_off_at = {at}, updated_at = {at}
         WHERE id = {id}"
    )
    .update()
    .await?;

    audit_org(ctx, "rfq_response.signed_off", "rfq_response", id).await
}

/// Decrypts every response on a submission, keyed by criterion.
pub async fn responses(vault: &UnlockedVault, submission_id: Uuid) -> laravel::Result<HashMap<Uuid, Value>> {
    let rows = RfqResponse::query()
        .filter(RfqResponse::submission_id.eq(submission_id))
        .get()
        .await?;
    let material = KeyMaterial::crk(vault.crk.clone());
    let mut out = HashMap::new();
    for row in rows {
        let body = keys::decrypt_field(&row.body_encrypted, row.dek_id, &material).await?;
        out.insert(
            row.criterion_id,
            json!({
                "id": row.id, "body": body, "wordCount": row.word_count, "authorship": row.authorship,
                "state": row.state, "signedOffName": row.signed_off_name, "signedOffAt": row.signed_off_at,
                "updatedAt": row.updated_at,
            }),
        );
    }
    Ok(out)
}

// --- Answer library and suggestions -----------------------------------------------------------

pub fn parse_tags(raw: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for tag in raw
        .split(',')
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty())
    {
        if !tags.contains(&tag) && tag.chars().count() <= 60 {
            tags.push(tag);
        }
    }
    tags.truncate(20);
    tags
}

pub async fn save_answer(
    ctx: &OrgContext,
    vault: &UnlockedVault,
    title: &str,
    tags: &str,
    body: &str,
) -> laravel::Result<Uuid> {
    if !ctx.can(Permission::RequestsCreate) {
        return Err(laravel::abort_with(403, "Your role cannot manage the answer library."));
    }
    let (title, body) = (title.trim(), body.trim());
    if title.is_empty() || title.chars().count() > 200 {
        return Err(invalid("Give the answer a title of up to 200 characters."));
    }
    if body.is_empty() || body.chars().count() > MAX_RESPONSE_CHARS {
        return Err(invalid("Answers must have text, up to 20,000 characters."));
    }
    let tags = Json(parse_tags(tags));
    let (encrypted, dek_id) = keys::encrypt_field(body, &org_wrap(ctx, vault, ANSWER_PURPOSE)).await?;
    let (org, by) = (ctx.org_id, &ctx.user_id);
    let id: Uuid = db::query!(
        "INSERT INTO rfq_answers (org_id, title, tags, body_encrypted, dek_id, created_by)
         VALUES ({org}, {title}, {tags}, {encrypted}, {dek_id}, {by}) RETURNING id"
    )
    .scalar()
    .await?
    .expect("inserted answer");

    audit_org(ctx, "rfq_answer.created", "rfq_answer", id).await?;
    Ok(id)
}

pub async fn delete_answer(ctx: &OrgContext, answer_id: Uuid) -> laravel::Result<()> {
    if !ctx.can(Permission::RequestsCreate) {
        return Err(laravel::abort_with(403, "Your role cannot manage the answer library."));
    }
    let org = ctx.org_id;
    let dek: Option<Uuid> =
        db::query!("DELETE FROM rfq_answers WHERE id = {answer_id} AND org_id = {org} RETURNING dek_id")
            .scalar()
            .await?;
    let dek = dek.ok_or_else(|| laravel::abort_with(404, "Answer not found."))?;
    keys::shred_data_key(dek).await?;
    audit_org(ctx, "rfq_answer.deleted", "rfq_answer", answer_id).await
}

const STOPWORDS: [&str; 24] = [
    "the",
    "and",
    "for",
    "with",
    "your",
    "you",
    "that",
    "this",
    "have",
    "from",
    "into",
    "will",
    "their",
    "they",
    "been",
    "demonstrated",
    "experience",
    "ability",
    "within",
    "including",
    "using",
    "provide",
    "skills",
    "knowledge",
];

/// The criterion's distinctive words, for matching library tags.
pub fn keywords(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !STOPWORDS.contains(&w.as_str()))
        .collect()
}

/// How well a library answer's tags fit a criterion: one point per tag found in the criterion.
pub fn tag_score(tags: &[String], criterion_text: &str) -> usize {
    let words = keywords(criterion_text);
    let lower = criterion_text.to_lowercase();
    tags.iter()
        .filter(|tag| words.contains(tag.as_str()) || (tag.contains(' ') && lower.contains(tag.as_str())))
        .count()
}

/// Earlier answers to show beside the editor, never filled in: this candidate's responses on
/// other RFQs the caller can see first, then library answers whose tags match the criterion.
pub async fn suggestions(
    ctx: &OrgContext,
    vault: &UnlockedVault,
    submission: &Submission,
    criteria: &[RfqCriterion],
) -> laravel::Result<HashMap<Uuid, Vec<Value>>> {
    let material = KeyMaterial::crk(vault.crk.clone());
    let (org, me, all) = (ctx.org_id, &ctx.user_id, ctx.can(Permission::SubmissionsViewAll));
    let (account, email, this) = (
        submission.candidate_account_id,
        &submission.responder_email,
        submission.id,
    );

    let earlier = if account.is_none() && email.is_none() {
        Vec::new()
    } else {
        db::query!(
            "SELECT x.criterion_id, x.body_encrypted, x.dek_id, x.updated_at, d.criteria, r.title
             FROM rfq_responses x JOIN submissions s ON s.id = x.submission_id JOIN requests r ON r.id = s.request_id
             JOIN rfq_details d ON d.request_id = r.id
             WHERE x.org_id = {org} AND r.org_id = {org} AND s.id <> {this} AND s.purged_at IS NULL
               AND ({all} OR r.created_by = {me})
               AND ((s.candidate_account_id IS NOT NULL AND s.candidate_account_id = {account})
                 OR (s.responder_email IS NOT NULL AND lower(s.responder_email) = lower({email})))
             ORDER BY x.updated_at DESC LIMIT 50"
        )
        .select()
        .await?
    };
    let library = db::query!("SELECT id, title, tags, body_encrypted, dek_id FROM rfq_answers WHERE org_id = {org} ORDER BY created_at DESC LIMIT 200")
        .select()
        .await?;

    let mut out: HashMap<Uuid, Vec<Value>> = HashMap::new();
    for criterion in criteria {
        let mut list = Vec::new();
        for row in &earlier {
            let theirs: Json<Vec<RfqCriterion>> = row.try_get("criteria")?;
            let criterion_id: Uuid = row.try_get("criterion_id")?;
            let prompt = theirs
                .0
                .iter()
                .find(|c| c.id == criterion_id)
                .map(|c| c.text.clone())
                .unwrap_or_default();
            if tag_score(&keywords(&prompt).into_iter().collect::<Vec<_>>(), &criterion.text) == 0 {
                continue;
            }
            list.push(json!({
                "source": "candidate",
                "title": format!("Earlier response: {}", row.try_get::<String>("title")?),
                "prompt": prompt,
                "body": keys::decrypt_field(&row.try_get::<String>("body_encrypted")?, row.try_get("dek_id")?, &material).await?,
            }));
            if list.len() >= 3 {
                break;
            }
        }

        let mut ranked: Vec<(usize, &db::AnyRow)> = library
            .iter()
            .filter_map(|row| {
                let tags = row.try_get::<Json<Vec<String>>>("tags").ok()?.0;
                Some((tag_score(&tags, &criterion.text), row))
            })
            .filter(|(score, _)| *score > 0)
            .collect();
        ranked.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        for (_, row) in ranked.into_iter().take(3) {
            list.push(json!({
                "source": "library",
                "id": row.try_get::<Uuid>("id")?,
                "title": row.try_get::<String>("title")?,
                "tags": row.try_get::<Json<Vec<String>>>("tags")?.0,
                "body": keys::decrypt_field(&row.try_get::<String>("body_encrypted")?, row.try_get("dek_id")?, &material).await?,
            }));
        }
        out.insert(criterion.id, list);
    }
    Ok(out)
}

pub async fn library(ctx: &OrgContext) -> laravel::Result<Vec<Value>> {
    let org = ctx.org_id;
    db::query!(
        "SELECT id, title, tags, created_at FROM rfq_answers WHERE org_id = {org} ORDER BY created_at DESC LIMIT 200"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(json!({
            "id": r.try_get::<Uuid>("id")?, "title": r.try_get::<String>("title")?,
            "tags": r.try_get::<Json<Vec<String>>>("tags")?.0, "createdAt": r.try_get::<Timestamp>("created_at")?,
        }))
    })
    .collect()
}

// --- Pricing pack ---------------------------------------------------------------------------

/// Dollars as typed ("85", "85.5", "$1,085.50") to cents, without floating point.
pub fn parse_cents(raw: &str) -> Option<i64> {
    let cleaned: String = raw.trim().trim_start_matches('$').replace(',', "");
    let (whole, fraction) = cleaned.split_once('.').unwrap_or((&cleaned, ""));
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    if !whole.chars().all(|c| c.is_ascii_digit()) || !fraction.chars().all(|c| c.is_ascii_digit()) || fraction.len() > 2
    {
        return None;
    }
    let whole: i64 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
    let fraction: i64 = format!("{fraction:0<2}").parse().ok()?;
    whole.checked_mul(100)?.checked_add(fraction)
}

/// A percentage as typed ("12.5") to basis points (1250). Same rules as [`parse_cents`].
pub fn parse_basis_points(raw: &str) -> Option<i64> {
    parse_cents(raw.trim().trim_end_matches('%'))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Margin {
    /// Basis points of the pay rate: 1250 is 12.5%.
    Percent(i64),
    /// Cents on top of the pay rate.
    Amount(i64),
}

impl Margin {
    pub fn cents(self, pay_rate_cents: i64) -> i64 {
        match self {
            // Half-cent rounds up, so the charge rate never understates the margin...
            Self::Percent(bp) => ((i128::from(pay_rate_cents) * i128::from(bp) + 5_000) / 10_000) as i64,
            Self::Amount(cents) => cents,
        }
    }

    fn parts(self) -> (&'static str, i64) {
        match self {
            Self::Percent(bp) => ("percent", bp),
            Self::Amount(cents) => ("amount", cents),
        }
    }
}

pub fn charge_rate_cents(pay_rate_cents: i64, margin: Margin) -> i64 {
    pay_rate_cents + margin.cents(pay_rate_cents)
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PricingInput {
    pub pay_rate: String,
    pub rate_unit: Option<String>,
    pub margin_kind: String,
    pub margin_value: String,
    pub gst_note: Option<String>,
    pub engagement_end: Option<String>,
}

pub async fn save_pricing(ctx: &OrgContext, submission_id: Uuid, input: PricingInput) -> laravel::Result<RfqPricing> {
    writable_submission_rfq(ctx, submission_id).await?;
    let pay = parse_cents(&input.pay_rate)
        .filter(|c| (1..=MAX_CENTS).contains(c))
        .ok_or_else(|| invalid("Enter the candidate's pay rate in dollars, like 85.50."))?;
    let margin = match input.margin_kind.as_str() {
        "percent" => parse_basis_points(&input.margin_value)
            .filter(|bp| *bp <= 100_000)
            .map(Margin::Percent)
            .ok_or_else(|| invalid("Enter the margin as a percentage, like 12.5."))?,
        "amount" => parse_cents(&input.margin_value)
            .filter(|c| *c <= MAX_CENTS)
            .map(Margin::Amount)
            .ok_or_else(|| invalid("Enter the margin in dollars, like 10.00."))?,
        _ => return Err(invalid("Choose a percentage or dollar margin.")),
    };
    let unit = input.rate_unit.unwrap_or_else(|| "hour".into());
    if !matches!(unit.as_str(), "hour" | "day") {
        return Err(invalid("Choose an hourly or daily rate."));
    }
    let end: Option<civil::Date> = blank(input.engagement_end)
        .map(|d| d.parse())
        .transpose()
        .map_err(|_| invalid("Enter the engagement end date as YYYY-MM-DD."))?;
    let gst = blank(input.gst_note);
    if gst.as_deref().is_some_and(|g| g.chars().count() > 300) {
        return Err(invalid("The GST note must be 300 characters or fewer."));
    }

    let charge = charge_rate_cents(pay, margin);
    let (kind, value) = margin.parts();
    let (org, by, at) = (ctx.org_id, &ctx.user_id, now());
    db::query!(
        "INSERT INTO rfq_pricing (submission_id, org_id, pay_rate_cents, rate_unit, margin_kind, margin_value, charge_rate_cents, gst_note, engagement_end, updated_by)
         VALUES ({submission_id}, {org}, {pay}, {unit}, {kind}, {value}, {charge}, {gst}, {end}, {by})
         ON CONFLICT (submission_id) DO UPDATE SET pay_rate_cents = EXCLUDED.pay_rate_cents, rate_unit = EXCLUDED.rate_unit,
           margin_kind = EXCLUDED.margin_kind, margin_value = EXCLUDED.margin_value, charge_rate_cents = EXCLUDED.charge_rate_cents,
           gst_note = EXCLUDED.gst_note, engagement_end = EXCLUDED.engagement_end, updated_by = EXCLUDED.updated_by, updated_at = {at}"
    )
    .insert()
    .await?;

    audit_org(ctx, "rfq_pricing.updated", "submission", submission_id).await?;
    pricing(submission_id)
        .await?
        .ok_or_else(|| laravel::Error::msg("Pricing vanished after saving."))
}

pub async fn pricing(submission_id: Uuid) -> laravel::Result<Option<RfqPricing>> {
    RfqPricing::find(submission_id).await
}

/// Shows the candidate their rate, margin, and end date (the DMP2 transparency clause), or stops.
pub async fn share_pricing(ctx: &OrgContext, submission_id: Uuid, shared: bool) -> laravel::Result<()> {
    writable_submission_rfq(ctx, submission_id).await?;
    let at = shared.then(now);
    let updated =
        db::query!("UPDATE rfq_pricing SET shared_with_candidate_at = {at} WHERE submission_id = {submission_id}")
            .update()
            .await?;
    if updated == 0 {
        return Err(laravel::abort_with(409, "Save the pricing before sharing it."));
    }
    let action = if shared {
        "rfq_pricing.shared"
    } else {
        "rfq_pricing.unshared"
    };
    audit_org(ctx, action, "submission", submission_id).await
}

pub fn present_pricing(pricing: &RfqPricing) -> Value {
    let margin_cents = pricing.charge_rate_cents - pricing.pay_rate_cents;
    json!({
        "payRateCents": pricing.pay_rate_cents,
        "rateUnit": pricing.rate_unit,
        "marginKind": pricing.margin_kind,
        "marginValue": pricing.margin_value,
        "marginCents": margin_cents,
        "chargeRateCents": pricing.charge_rate_cents,
        "gstNote": pricing.gst_note,
        "engagementEnd": pricing.engagement_end,
        "sharedWithCandidateAt": pricing.shared_with_candidate_at,
        "updatedAt": pricing.updated_at,
    })
}

/// Pricing packs shared with this job seeker, keyed by application.
pub async fn shared_with_candidate(candidate_account_id: Uuid) -> laravel::Result<HashMap<Uuid, Value>> {
    let rows = db::query!(
        "SELECT p.submission_id FROM rfq_pricing p JOIN submissions s ON s.id = p.submission_id
         WHERE s.candidate_account_id = {candidate_account_id} AND s.purged_at IS NULL AND p.shared_with_candidate_at IS NOT NULL"
    )
    .select()
    .await?;
    let mut out = HashMap::new();
    for row in rows {
        let id: Uuid = row.try_get("submission_id")?;
        if let Some(pricing) = pricing(id).await? {
            out.insert(id, present_pricing(&pricing));
        }
    }
    Ok(out)
}

/// Retention: a purged application's responses are crypto-shredded and its pricing removed.
pub async fn purge_submission(submission_id: Uuid) -> laravel::Result<()> {
    let deks: Vec<Uuid> =
        db::query!("DELETE FROM rfq_responses WHERE submission_id = {submission_id} RETURNING dek_id")
            .select()
            .await?
            .iter()
            .map(|r| r.try_get("dek_id"))
            .collect::<laravel::Result<_>>()?;
    for dek in deks {
        keys::shred_data_key(dek).await?;
    }
    db::query!("DELETE FROM rfq_pricing WHERE submission_id = {submission_id}")
        .delete()
        .await?;
    Ok(())
}

// --- Dashboard ------------------------------------------------------------------------------

/// Open RFQs the caller manages, soonest closing first; RFQs with no closing time go last.
pub async fn open_rfqs(ctx: &OrgContext) -> laravel::Result<Vec<Value>> {
    let (org, me, all) = (ctx.org_id, &ctx.user_id, ctx.can(Permission::SubmissionsViewAll));
    let stages = SUBMITTED_STAGES;
    let since = now();
    let rows = db::query!(
        "SELECT r.id, r.title, d.buyer_agency, d.closes_at, d.max_candidates,
                (SELECT count(*) FROM submissions s WHERE s.request_id = r.id AND s.purged_at IS NULL AND s.status IN ({...stages})) AS used
         FROM rfq_details d JOIN requests r ON r.id = d.request_id
         WHERE d.org_id = {org} AND r.org_id = {org} AND d.is_rfq AND r.status IN ('open', 'closing_soon')
           AND ({all} OR r.created_by = {me}) AND (d.closes_at IS NULL OR d.closes_at > {since})
         ORDER BY d.closes_at ASC NULLS LAST, r.created_at DESC"
    )
    .select()
    .await?;

    rows.iter()
        .map(|r| {
            let closes_at: Option<Timestamp> = r.try_get("closes_at")?;
            Ok(json!({
                "id": r.try_get::<Uuid>("id")?,
                "title": r.try_get::<String>("title")?,
                "buyerAgency": r.try_get::<Option<String>>("buyer_agency")?,
                "maxCandidates": r.try_get::<i32>("max_candidates")?,
                "slotsUsed": r.try_get::<i64>("used")?,
                "countdown": closes_at.map(|at| countdown(at, since)).transpose()?,
            }))
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_times_are_canberra_wall_clock() {
        let summer = closes_at_from_canberra("2026-12-09", None).unwrap();
        assert_eq!(summer.to_string(), "2026-12-09T12:59:00Z");
        let winter = closes_at_from_canberra("2026-06-09", Some("14:00")).unwrap();
        assert_eq!(winter.to_string(), "2026-06-09T04:00:00Z");
        assert_eq!(canberra_label(summer).unwrap(), "11:59pm AEDT, 9 Dec");
        assert_eq!(canberra_label(winter).unwrap(), "2:00pm AEST, 9 Jun");
    }

    #[test]
    fn countdowns_escalate_inside_two_days() {
        let closes = closes_at_from_canberra("2026-12-09", None).unwrap();
        let at = |s: &str| s.parse::<Timestamp>().unwrap();
        let far = countdown(closes, at("2026-12-07T08:59:00Z")).unwrap();
        assert_eq!((far.label.as_str(), far.urgency), ("Closes in 2d 4h", "ok"));
        assert_eq!(far.closes_label, "11:59pm AEDT, 9 Dec");
        assert_eq!(countdown(closes, at("2026-12-08T00:00:00Z")).unwrap().urgency, "soon");
        let near = countdown(closes, at("2026-12-09T10:30:00Z")).unwrap();
        assert_eq!((near.label.as_str(), near.urgency), ("Closes in 2h 29m", "urgent"));
        assert_eq!(countdown(closes, at("2026-12-09T13:00:00Z")).unwrap().urgency, "closed");
    }

    #[test]
    fn money_is_parsed_and_priced_in_cents() {
        assert_eq!(parse_cents("85"), Some(8_500));
        assert_eq!(parse_cents("$1,085.5"), Some(108_550));
        assert_eq!(parse_cents("0.07"), Some(7));
        assert_eq!(parse_cents("85.555"), None);
        assert_eq!(parse_cents("-5"), None);
        assert_eq!(parse_cents("abc"), None);
        assert_eq!(parse_basis_points("12.5%"), Some(1_250));

        assert_eq!(charge_rate_cents(8_550, Margin::Percent(1_250)), 9_619);
        assert_eq!(charge_rate_cents(10_000, Margin::Percent(1_500)), 11_500);
        assert_eq!(charge_rate_cents(8_550, Margin::Amount(1_200)), 9_750);
        assert_eq!(charge_rate_cents(1, Margin::Percent(5_000)), 2);
    }

    #[test]
    fn words_are_counted_on_whitespace() {
        assert_eq!(word_count("  Led a  team of\n\nfive engineers. "), 6);
        assert_eq!(word_count(""), 0);
    }

    #[test]
    fn library_tags_match_criterion_keywords() {
        let criterion = "Demonstrated experience with stakeholder engagement and Agile delivery";
        let tags = vec![
            "stakeholder engagement".to_owned(),
            "agile".to_owned(),
            "cloud".to_owned(),
        ];
        assert_eq!(tag_score(&tags, criterion), 2);
        assert_eq!(tag_score(&["experience".to_owned()], criterion), 0);
    }
}
