//! Right to represent: a candidate grants one organisation the right to put them forward for one
//! role, or for one buyer opportunity (such as BuyICT `LH-08685`). Progressing an application to
//! shortlist or later needs an active grant, and two agencies holding grants for the same
//! opportunity are flagged to the candidate and both agencies without naming either agency.

use hmac::{Hmac, KeyInit, Mac};
use laravel::db;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::Sha256;

use crate::access::guards::{CandidateContext, OrgContext};
use crate::audit::{self, Entry};
use crate::config::recruvault::Recruvault;
use crate::domain::review::can_manage_request;
use crate::http::RequestMeta;
use crate::jobs::NotifyDuplicateRepresentation;
use crate::models::{ActorType, JobRequest, Submission};

pub const NOTICE_VERSION: &str = "representation-2026-12";

/// Stages that put a candidate in front of the buyer, so they need the right to represent.
pub const PROGRESSED_STATUSES: [&str; 5] = ["shortlisted", "interview", "offer", "accepted", "placed"];

pub const DUPLICATE_NOTICE: &str = "Another representation exists for this opportunity.";

const REF_MAX: usize = 64;

fn now() -> Timestamp {
    laravel::now().into()
}

/// Trimmed and upper-cased so `lh-08685 ` and `LH-08685` are the same opportunity.
pub fn normalise_ref(raw: Option<&str>) -> laravel::Result<Option<String>> {
    let Some(value) = raw.map(|r| r.trim().to_uppercase()).filter(|r| !r.is_empty()) else {
        return Ok(None);
    };
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/' | '.' | ' ');
    if value.chars().count() > REF_MAX || !value.chars().all(allowed) {
        return Err(laravel::abort_with(
            422,
            "Use up to 64 letters, numbers, spaces, or - _ / . for the opportunity reference.",
        ));
    }
    Ok(Some(value))
}

pub fn is_required(request: &JobRequest) -> bool {
    request.opportunity_ref.is_some() || request.representation_required
}

/// The wording the candidate agrees to. It is stored with the grant, so later changes to this
/// text never alter what an earlier candidate saw.
pub fn notice(org_name: &str, request: &JobRequest) -> String {
    let target = match &request.opportunity_ref {
        Some(reference) => format!("the buyer opportunity {reference} (role: {})", request.title),
        None => format!("the role {}", request.title),
    };
    format!(
        "I give {org_name} the right to represent me and submit my application for {target}. \
         I understand that if more than one agency submits me for the same opportunity, the buyer \
         usually withdraws every submission. I can revoke this consent at any time."
    )
}

/// A keyed hash of the normalised address, so an anonymous responder can be matched across
/// organisations without storing their email for matching.
pub fn email_hash(email: &str) -> String {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(Recruvault::current().auth_secret.as_bytes())
        .expect("HMAC accepts any key length");
    mac.update(format!("representation-email:v1:{}", email.trim().to_lowercase()).as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// A date-only expiry means the end of that day, UTC. It must be in the future.
pub fn parse_expiry(raw: Option<&str>) -> laravel::Result<Option<Timestamp>> {
    let Some(raw) = raw.map(str::trim).filter(|r| !r.is_empty()) else {
        return Ok(None);
    };
    let full = if raw.len() == 10 {
        format!("{raw}T23:59:59Z")
    } else {
        raw.to_owned()
    };
    let at: Timestamp = full
        .parse()
        .map_err(|_| laravel::abort_with(422, "Enter a valid end date for the representation consent."))?;
    if at <= now() {
        return Err(laravel::abort_with(
            422,
            "The representation consent end date must be in the future.",
        ));
    }
    Ok(Some(at))
}

pub struct Candidate<'a> {
    pub account_id: Option<Uuid>,
    pub email: Option<&'a str>,
}

/// Another organisation's active grant for the same candidate and opportunity.
pub struct Holder {
    id: Uuid,
    org_id: Uuid,
}

async fn other_holders(org_id: Uuid, opportunity_ref: &str, candidate: &Candidate<'_>) -> laravel::Result<Vec<Holder>> {
    let (account, hash, at) = (candidate.account_id, candidate.email.map(email_hash), now());
    db::query!(
        "SELECT id, org_id FROM representation_consents
         WHERE opportunity_ref = {opportunity_ref} AND org_id <> {org_id} AND revoked_at IS NULL
           AND (expires_at IS NULL OR expires_at > {at})
           AND (candidate_account_id = {account} OR email_hash = {hash})"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(Holder {
            id: r.try_get("id")?,
            org_id: r.try_get("org_id")?,
        })
    })
    .collect()
}

/// Whether another organisation currently holds this candidate's consent for the role's
/// opportunity. Neither side learns who the other is.
pub async fn has_duplicate(request: &JobRequest, candidate: &Candidate<'_>) -> laravel::Result<bool> {
    match &request.opportunity_ref {
        Some(reference) => Ok(!other_holders(request.org_id, reference, candidate).await?.is_empty()),
        None => Ok(false),
    }
}

pub struct Grant {
    pub expires_at: Option<Timestamp>,
    pub duplicate_acknowledged: bool,
}

pub struct Granted {
    consent_id: Uuid,
    duplicates: Vec<Holder>,
}

/// Checks a grant before anything is written. A duplicate the candidate wasn't shown (it
/// appeared after the page loaded) sends them back to read the warning.
pub async fn prepare(request: &JobRequest, candidate: &Candidate<'_>, grant: &Grant) -> laravel::Result<Vec<Holder>> {
    let Some(reference) = &request.opportunity_ref else {
        return Ok(Vec::new());
    };
    let duplicates = other_holders(request.org_id, reference, candidate).await?;
    if !duplicates.is_empty() && !grant.duplicate_acknowledged {
        return Err(laravel::abort_with(
            422,
            "Another agency already has your consent to represent you for this opportunity. Reload the page and read the warning before you continue.",
        ));
    }
    Ok(duplicates)
}

/// Records the grant; call inside the submission's transaction.
pub async fn insert(
    request: &JobRequest,
    org_name: &str,
    submission_id: Uuid,
    candidate: &Candidate<'_>,
    grant: &Grant,
    duplicates: Vec<Holder>,
) -> laravel::Result<Granted> {
    let (org_id, request_id, account) = (request.org_id, request.id, candidate.account_id);
    let scope = if request.opportunity_ref.is_some() {
        "opportunity"
    } else {
        "role"
    };
    let (reference, text) = (&request.opportunity_ref, notice(org_name, request));
    let hash = candidate.email.map(email_hash).unwrap_or_default();
    let detected = (!duplicates.is_empty()).then(now);
    let expires_at = grant.expires_at;
    let consent_id: Uuid = db::query!(
        "INSERT INTO representation_consents
            (org_id, request_id, submission_id, scope, opportunity_ref, candidate_account_id, email_hash,
             notice_version, notice_text, expires_at, duplicate_detected_at)
         VALUES ({org_id}, {request_id}, {submission_id}, {scope}, {reference}, {account}, {hash},
                 {NOTICE_VERSION}, {text}, {expires_at}, {detected})
         RETURNING id"
    )
    .scalar()
    .await?
    .expect("inserted representation consent");
    Ok(Granted { consent_id, duplicates })
}

/// Audits the grant and, for a duplicate, flags and notifies each other holder. The other
/// organisation learns only that another representation exists, never who holds it.
pub async fn after_grant(
    granted: Granted,
    request: &JobRequest,
    actor: (ActorType, &str),
    meta: &RequestMeta,
) -> laravel::Result<()> {
    let consent_id = granted.consent_id.to_string();
    let entry = |action: &str| {
        Entry::new(
            actor.0,
            Some(actor.1),
            action,
            "representation_consent",
            Some(&consent_id),
        )
        .org(request.org_id)
        .meta(meta)
    };
    audit::record(entry("representation.granted")).await?;
    if granted.duplicates.is_empty() {
        return Ok(());
    }
    audit::record(entry("representation.duplicate_detected")).await?;

    let at = now();
    for Holder { id, org_id } in granted.duplicates {
        db::query!(
            "UPDATE representation_consents SET duplicate_detected_at = {at} WHERE id = {id} AND duplicate_detected_at IS NULL"
        )
        .update()
        .await?;
        audit::record(
            Entry::new(
                ActorType::System,
                None,
                "representation.duplicate_detected",
                "representation_consent",
                Some(&id.to_string()),
            )
            .org(org_id),
        )
        .await?;
        NotifyDuplicateRepresentation { consent_id: id }.dispatch().await?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Active,
    Revoked,
    Expired,
    Missing,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub required: bool,
    pub status: State,
    pub duplicate: bool,
    pub opportunity_ref: Option<String>,
    pub granted_at: Option<Timestamp>,
    pub expires_at: Option<Timestamp>,
}

/// The representation an organisation holds for one application: a grant made with it, or an
/// opportunity-wide grant the same candidate gave this organisation for the same reference.
pub async fn status_for(submission: &Submission, request: &JobRequest) -> laravel::Result<Status> {
    let (org_id, submission_id, request_id) = (request.org_id, submission.id, request.id);
    let candidate = Candidate {
        account_id: submission.candidate_account_id,
        email: submission.responder_email.as_deref(),
    };
    let (account, hash, reference) = (
        candidate.account_id,
        candidate.email.map(email_hash),
        &request.opportunity_ref,
    );
    let rows = db::query!(
        "SELECT granted_at, expires_at, revoked_at FROM representation_consents
         WHERE org_id = {org_id} AND (submission_id = {submission_id}
            OR ((candidate_account_id = {account} OR email_hash = {hash})
                AND (request_id = {request_id} OR (scope = 'opportunity' AND opportunity_ref = {reference}))))
         ORDER BY granted_at DESC"
    )
    .select()
    .await?;

    let mut grants = Vec::new();
    for row in &rows {
        let expires_at: Option<Timestamp> = row.try_get("expires_at")?;
        let state = state_of(row.try_get("revoked_at")?, expires_at);
        grants.push((state, row.try_get::<Timestamp>("granted_at")?, expires_at));
    }
    let chosen = grants.iter().find(|g| g.0 == State::Active).or_else(|| grants.first());

    Ok(Status {
        required: is_required(request),
        status: chosen.map_or(State::Missing, |g| g.0),
        duplicate: has_duplicate(request, &candidate).await?,
        opportunity_ref: request.opportunity_ref.clone(),
        granted_at: chosen.map(|g| g.1),
        expires_at: chosen.and_then(|g| g.2),
    })
}

fn state_of(revoked_at: Option<Timestamp>, expires_at: Option<Timestamp>) -> State {
    if revoked_at.is_some() {
        State::Revoked
    } else if expires_at.is_some_and(|e| e <= now()) {
        State::Expired
    } else {
        State::Active
    }
}

/// Blocks a move to shortlist or later without an active grant, for roles that need one.
pub async fn guard_progression(
    ctx: &OrgContext,
    submission: &Submission,
    request: &JobRequest,
    status: &str,
) -> laravel::Result<()> {
    if !PROGRESSED_STATUSES.contains(&status) || !is_required(request) {
        return Ok(());
    }
    let current = status_for(submission, request).await?;
    if current.status == State::Active {
        return Ok(());
    }

    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            "representation.blocked",
            "submission",
            Some(&submission.id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await?;
    let reason = match current.status {
        State::Revoked => "the candidate has revoked their consent",
        State::Expired => "the candidate's consent has expired",
        _ => "the candidate hasn't given consent",
    };
    Err(laravel::abort_with(
        409,
        format!(
            "You can't move this candidate to shortlist or later because {reason} for you to represent them for this role. Send them a new secure link to ask for consent."
        ),
    ))
}

/// Sets a role's opportunity reference and whether representation consent is required. `None`
/// keeps the current value; `Some(None)` clears the reference.
pub async fn update_settings(
    ctx: &OrgContext,
    request_id: Uuid,
    opportunity_ref: Option<Option<&str>>,
    required: Option<bool>,
) -> laravel::Result<()> {
    let request = JobRequest::find(request_id)
        .await?
        .filter(|r| r.org_id == ctx.org_id && can_manage_request(ctx, &r.created_by))
        .ok_or_else(|| laravel::abort_with(404, "Request not found."))?;
    let reference = match opportunity_ref {
        Some(raw) => normalise_ref(raw)?,
        None => request.opportunity_ref,
    };
    let required = required.unwrap_or(request.representation_required);

    db::query!(
        "UPDATE requests SET opportunity_ref = {reference}, representation_required = {required} WHERE id = {request_id}"
    )
    .update()
    .await?;
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            "request.representation_updated",
            "request",
            Some(&request_id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

/// The candidate's own grants. Grants made through a link match by email only once the address
/// is verified, so an unverified account can't claim someone else's.
pub async fn for_candidate(ctx: &CandidateContext, email_verified: bool) -> laravel::Result<Vec<Value>> {
    let (account, hash) = (ctx.candidate_account_id, email_hash(&ctx.user_email));
    db::query!(
        "SELECT c.id, c.scope, c.opportunity_ref, c.granted_at, c.expires_at, c.revoked_at, r.title, o.name AS org_name
         FROM representation_consents c JOIN requests r ON r.id = c.request_id JOIN organisations o ON o.id = c.org_id
         WHERE c.candidate_account_id = {account} OR ({email_verified} AND c.email_hash = {hash})
         ORDER BY c.granted_at DESC"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        let expires_at: Option<Timestamp> = r.try_get("expires_at")?;
        let revoked_at: Option<Timestamp> = r.try_get("revoked_at")?;
        Ok(json!({
            "id": r.try_get::<Uuid>("id")?, "orgName": r.try_get::<String>("org_name")?,
            "roleTitle": r.try_get::<String>("title")?, "scope": r.try_get::<String>("scope")?,
            "opportunityRef": r.try_get::<Option<String>>("opportunity_ref")?,
            "grantedAt": r.try_get::<Timestamp>("granted_at")?, "expiresAt": expires_at,
            "revokedAt": revoked_at, "status": state_of(revoked_at, expires_at),
        }))
    })
    .collect()
}

pub async fn revoke(ctx: &CandidateContext, email_verified: bool, id: Uuid) -> laravel::Result<()> {
    let (account, hash) = (ctx.candidate_account_id, email_hash(&ctx.user_email));
    let row = db::query!(
        "SELECT org_id, revoked_at IS NOT NULL AS revoked FROM representation_consents
         WHERE id = {id} AND (candidate_account_id = {account} OR ({email_verified} AND email_hash = {hash}))"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::abort_with(404, "Not found."))?;
    if row.try_get::<bool>("revoked")? {
        return Ok(());
    }

    let at = now();
    db::query!("UPDATE representation_consents SET revoked_at = {at} WHERE id = {id}")
        .update()
        .await?;
    let actor = account.to_string();
    audit::record(
        Entry::new(
            ActorType::Candidate,
            Some(&actor),
            "representation.revoked",
            "representation_consent",
            Some(&id.to_string()),
        )
        .org(row.try_get("org_id")?)
        .meta(&RequestMeta::current()),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_opportunity_references() {
        assert_eq!(
            normalise_ref(Some("  lh-08685 ")).ok().flatten().as_deref(),
            Some("LH-08685")
        );
        assert_eq!(normalise_ref(Some("   ")).ok().flatten(), None);
        assert!(normalise_ref(Some("<script>")).is_err());
    }
}
