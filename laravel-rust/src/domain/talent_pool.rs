//! Consented talent rediscovery. A past applicant may ask one organisation to keep them in mind
//! for future roles. Only those opt-ins, and only the preferences each person chose to share, ever
//! reach a recruiter; everyone else stays invisible, as with matched alerts (`matching`,
//! `job_alerts`). Suggestions never contact anyone: a recruiter invites or dismisses each one.

use laravel::db::{self, Json};
use laravel::str::Uuid;
use laravel::time::{SignedDuration, Timestamp};
use serde::Serialize;
use serde_json::{Value, json};

use crate::access::guards::{CandidateContext, Denied, OrgContext};
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::domain::matching::{self, CLEARANCE_ORDER, Preferences, Role, clearance_rank};
use crate::domain::requests::{self, Recipient};
use crate::domain::review::can_manage_request;
use crate::http::RequestMeta;
use crate::jobs::RefreshPoolSuggestions;
use crate::models::{ActorType, JobRequest, RequestStatus, TalentPoolOptIn};

/// How long one grant lasts before the candidate must renew it.
pub const TERM: SignedDuration = SignedDuration::from_hours(365 * 24);
pub const REMINDER_WINDOW: SignedDuration = SignedDuration::from_hours(14 * 24);
/// The share of a role's skills an opt-in must cover, the same default matched alerts use.
pub const MINIMUM_SKILL_SCORE: i32 = 50;
pub const AVAILABILITY: [&str; 4] = [
    "immediately",
    "within_a_month",
    "within_three_months",
    "open_to_conversations",
];

fn now() -> Timestamp {
    laravel::now().into()
}

fn invalid(message: &str) -> laravel::Error {
    laravel::abort_with(422, message)
}

pub fn term_end(from: Timestamp) -> Timestamp {
    from.checked_add(TERM).unwrap_or(from)
}

/// What the candidate chooses to share with one organisation. Nothing else about them is shown.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub skills: Vec<String>,
    pub locations: Vec<String>,
    pub clearance_level: Option<String>,
    pub availability: Option<String>,
}

fn validate(snapshot: &Snapshot) -> laravel::Result<()> {
    if snapshot.skills.is_empty() {
        return Err(invalid(
            "Add at least one skill so the organisation can match you to future roles.",
        ));
    }
    if snapshot.skills.iter().any(|s| s.chars().count() > 80)
        || snapshot.locations.iter().any(|l| l.chars().count() > 120)
    {
        return Err(invalid(
            "Keep skills under 80 characters and locations under 120 characters.",
        ));
    }
    if snapshot
        .clearance_level
        .as_deref()
        .is_some_and(|c| !CLEARANCE_ORDER.contains(&c))
    {
        return Err(invalid("Choose a supported clearance level."));
    }
    if snapshot
        .availability
        .as_deref()
        .is_some_and(|a| !AVAILABILITY.contains(&a))
    {
        return Err(invalid("Choose a supported availability."));
    }
    Ok(())
}

async fn audit_candidate(account: Uuid, action: &str, opt_in_id: Uuid, org_id: Uuid) -> laravel::Result<()> {
    let actor = account.to_string();
    audit::record(
        Entry::new(
            ActorType::Candidate,
            Some(&actor),
            action,
            "talent_pool_opt_in",
            Some(&opt_in_id.to_string()),
        )
        .org(org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

async fn audit_org(ctx: &OrgContext, action: &str, suggestion_id: Uuid) -> laravel::Result<()> {
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            action,
            "talent_pool_suggestion",
            Some(&suggestion_id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

/// A completed application to the organisation, the only way into its talent pool.
pub async fn has_applied(account: Uuid, org_id: Uuid) -> laravel::Result<bool> {
    Ok(db::query!(
        "SELECT 1 FROM submissions s JOIN requests r ON r.id = s.request_id
         WHERE s.candidate_account_id = {account} AND r.org_id = {org_id} AND s.status <> 'started' LIMIT 1"
    )
    .select_one()
    .await?
    .is_some())
}

/// Suggestions follow the pool, so every open role is re-matched after a grant, renewal or change.
async fn refresh_open_roles(org_id: Uuid) -> laravel::Result<()> {
    let roles: Vec<Uuid> =
        db::query!("SELECT id FROM requests WHERE org_id = {org_id} AND status IN ('open', 'closing_soon')")
            .select()
            .await?
            .iter()
            .map(|r| r.try_get("id"))
            .collect::<laravel::Result<_>>()?;
    for request_id in roles {
        RefreshPoolSuggestions { request_id }.dispatch().await?;
    }
    Ok(())
}

/// Grants, or re-grants with a fresh term, one organisation permission to consider the candidate.
pub async fn grant(ctx: &CandidateContext, org_id: Uuid, snapshot: Snapshot) -> laravel::Result<Uuid> {
    validate(&snapshot)?;
    let account = ctx.candidate_account_id;
    if !has_applied(account, org_id).await? {
        return Err(laravel::abort_with(
            404,
            "You can only join the talent pool of an organisation you have applied to.",
        ));
    }

    let at = now();
    let expires = term_end(at);
    let (skills, locations) = (Json(snapshot.skills), Json(snapshot.locations));
    let (clearance, availability) = (snapshot.clearance_level, snapshot.availability);
    let id = db::transaction(async |_| {
        let id: Uuid = db::query!(
            "INSERT INTO talent_pool_opt_ins (candidate_account_id, org_id, skills, locations, clearance_level, availability, granted_at, expires_at, updated_at)
             VALUES ({account}, {org_id}, {skills}, {locations}, {clearance}, {availability}, {at}, {expires}, {at})
             ON CONFLICT (candidate_account_id, org_id) DO UPDATE SET skills = EXCLUDED.skills, locations = EXCLUDED.locations,
               clearance_level = EXCLUDED.clearance_level, availability = EXCLUDED.availability, granted_at = EXCLUDED.granted_at,
               expires_at = EXCLUDED.expires_at, revoked_at = NULL, expired_at = NULL, reminder_sent_at = NULL, updated_at = EXCLUDED.updated_at
             RETURNING id"
        )
        .scalar()
        .await?
        .expect("upserted opt-in");
        refresh_open_roles(org_id).await?;
        Ok(id)
    })
    .await?;

    audit_candidate(account, "talent_pool.opted_in", id, org_id).await?;
    Ok(id)
}

/// Withdraws a grant. Open suggestions go with it, so a recruiter's page stops showing the person.
pub async fn revoke(ctx: &CandidateContext, opt_in_id: Uuid) -> laravel::Result<()> {
    let (account, at) = (ctx.candidate_account_id, now());
    let org_id: Uuid = db::transaction(async |_| {
        let org_id: Uuid = db::query!(
            "UPDATE talent_pool_opt_ins SET revoked_at = {at}, updated_at = {at}
             WHERE id = {opt_in_id} AND candidate_account_id = {account} AND revoked_at IS NULL RETURNING org_id"
        )
        .scalar()
        .await?
        .ok_or_else(|| laravel::abort_with(404, "Opt-in not found."))?;
        db::query!("DELETE FROM talent_pool_suggestions WHERE opt_in_id = {opt_in_id} AND status = 'open'")
            .delete()
            .await?;
        Ok(org_id)
    })
    .await?;

    audit_candidate(account, "talent_pool.revoked", opt_in_id, org_id).await
}

/// Extends a grant for another term. `owner` is the signed-in candidate; `None` is the signed
/// renewal link, which carries its own proof. A withdrawn grant is never revived this way.
pub async fn renew(opt_in_id: Uuid, owner: Option<Uuid>) -> laravel::Result<Timestamp> {
    let at = now();
    let expires = term_end(at);
    let row = db::transaction(async |_| {
        let row = db::query!(
            "UPDATE talent_pool_opt_ins SET expires_at = {expires}, expired_at = NULL, reminder_sent_at = NULL, updated_at = {at}
             WHERE id = {opt_in_id} AND ({owner}::uuid IS NULL OR candidate_account_id = {owner}) AND revoked_at IS NULL
             RETURNING org_id, candidate_account_id"
        )
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort_with(404, "This opt-in was withdrawn or no longer exists."))?;
        refresh_open_roles(row.try_get("org_id")?).await?;
        Ok(row)
    })
    .await?;

    audit_candidate(
        row.try_get("candidate_account_id")?,
        "talent_pool.renewed",
        opt_in_id,
        row.try_get("org_id")?,
    )
    .await?;
    Ok(expires)
}

fn state(opt_in: &TalentPoolOptIn, at: Timestamp) -> &'static str {
    if opt_in.revoked_at.is_some() {
        "revoked"
    } else if opt_in.expired_at.is_some() || opt_in.expires_at <= at {
        "expired"
    } else {
        "active"
    }
}

/// "Organisations that can contact me about future roles", for the candidate's own view and API.
pub async fn list_for_candidate(account: Uuid) -> laravel::Result<Vec<Value>> {
    let at = now();
    let opt_ins = TalentPoolOptIn::query()
        .filter(TalentPoolOptIn::candidate_account_id.eq(account))
        .get()
        .await?;
    let mut out = Vec::new();
    for o in opt_ins {
        let org_name: Option<String> = db::query!("SELECT name FROM organisations WHERE id = {o.org_id}")
            .scalar()
            .await?;
        out.push(json!({
            "id": o.id, "orgId": o.org_id, "orgName": org_name.unwrap_or_default(), "state": state(&o, at),
            "skills": o.skills.0, "locations": o.locations.0, "clearanceLevel": o.clearance_level,
            "availability": o.availability, "grantedAt": o.granted_at, "expiresAt": o.expires_at,
            "revokedAt": o.revoked_at,
        }));
    }
    out.sort_by(|a, b| a["orgName"].as_str().cmp(&b["orgName"].as_str()));
    Ok(out)
}

/// Organisations the candidate has applied to, and whether each holds a current grant.
pub async fn eligible_organisations(account: Uuid) -> laravel::Result<Vec<Value>> {
    let at = now();
    db::query!(
        "SELECT DISTINCT o.id, o.name, EXISTS (
            SELECT 1 FROM talent_pool_opt_ins p WHERE p.org_id = o.id AND p.candidate_account_id = {account}
              AND p.revoked_at IS NULL AND p.expired_at IS NULL AND p.expires_at > {at}) AS opted_in
         FROM submissions s JOIN requests r ON r.id = s.request_id JOIN organisations o ON o.id = r.org_id
         WHERE s.candidate_account_id = {account} AND s.status <> 'started' ORDER BY o.name"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(json!({
            "orgId": r.try_get::<Uuid>("id")?, "orgName": r.try_get::<String>("name")?,
            "optedIn": r.try_get::<bool>("opted_in")?,
        }))
    })
    .collect()
}

/// Pre-fills the opt-in form from what the candidate already keeps, so sharing is one decision.
pub async fn default_snapshot(account: Uuid) -> laravel::Result<Value> {
    let profile = db::query!(
        "SELECT skills, location, clearance_level FROM discovery_profiles WHERE candidate_account_id = {account}"
    )
    .select_one()
    .await?;
    let alerts =
        db::query!("SELECT skills, locations FROM job_alert_subscriptions WHERE candidate_account_id = {account}")
            .select_one()
            .await?;
    let list = |row: &Option<db::AnyRow>, column: &str| {
        row.as_ref()
            .and_then(|r| r.try_get::<Json<Vec<String>>>(column).ok())
            .map(|j| j.0)
            .filter(|v| !v.is_empty())
    };
    let location: Option<String> = profile
        .as_ref()
        .and_then(|r| r.try_get::<Option<String>>("location").ok().flatten());
    Ok(json!({
        "skills": list(&profile, "skills").or_else(|| list(&alerts, "skills")).unwrap_or_default(),
        "locations": list(&alerts, "locations").unwrap_or_else(|| location.into_iter().collect()),
        "clearanceLevel": profile.as_ref().and_then(|r| r.try_get::<Option<String>>("clearance_level").ok().flatten()),
    }))
}

/// The opt-in offered after an application, and whether the candidate already holds one.
pub async fn offer_after_application(account: Uuid, org_id: Uuid) -> laravel::Result<Option<Value>> {
    let eligible = eligible_organisations(account).await?;
    let Some(org) = eligible.into_iter().find(|o| o["orgId"] == json!(org_id)) else {
        return Ok(None);
    };
    Ok(Some(json!({
        "orgId": org_id, "orgName": org["orgName"], "optedIn": org["optedIn"],
        "defaults": default_snapshot(account).await?,
    })))
}

// --- Suggestions ------------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub struct Fit {
    pub score: i32,
    pub matched_skills: Vec<String>,
    /// `None` when the role states no clearance requirement.
    pub clearance_met: Option<bool>,
}

/// Scores one opt-in against a role with the matched-alert rules, using only the shared snapshot.
pub fn fit(
    role_skills: &[String],
    role_location: Option<&str>,
    clearance_required: Option<&str>,
    snapshot: &Snapshot,
) -> Option<Fit> {
    let role = Role {
        skills: role_skills,
        location: role_location,
        employment_type: None,
        work_arrangement: None,
        salary_min: None,
        salary_max: None,
    };
    let prefs = Preferences {
        skills: &snapshot.skills,
        locations: &snapshot.locations,
        employment_types: &[],
        work_arrangements: &[],
        minimum_salary: None,
    };
    let result = matching::evaluate(&role, &prefs, MINIMUM_SKILL_SCORE);
    if !result.matches {
        return None;
    }
    let clearance_met = clearance_required
        .filter(|c| !c.is_empty() && *c != "none")
        .map(|required| clearance_rank(snapshot.clearance_level.as_deref()) >= clearance_rank(Some(required)));

    Some(Fit {
        score: result.score,
        matched_skills: result.matched_skills,
        clearance_met,
    })
}

async fn clearance_required(request_id: Uuid) -> laravel::Result<Option<String>> {
    Ok(
        db::query!("SELECT clearance_required FROM requests WHERE id = {request_id}")
            .select_one()
            .await?
            .and_then(|r| r.try_get::<Option<String>>("clearance_required").ok().flatten()),
    )
}

fn is_open(role: &JobRequest, at: Timestamp) -> bool {
    matches!(role.status, RequestStatus::Open | RequestStatus::ClosingSoon) && role.expires_at.is_none_or(|e| e > at)
}

/// Re-matches one role against its organisation's current opt-in pool.
///
/// APP 1.7: this ranks people for a human to review, so it is a computer-assisted decision and
/// must be listed in the automated-decision register (W5) as "Talent pool suggestions". It never
/// contacts, rejects, or progresses anyone; a recruiter invites or dismisses each suggestion.
pub async fn refresh_suggestions(request_id: Uuid) -> laravel::Result<usize> {
    let Some(role) = JobRequest::find(request_id).await? else {
        return Ok(0);
    };
    let at = now();
    if !is_open(&role, at) {
        db::query!("DELETE FROM talent_pool_suggestions WHERE request_id = {request_id} AND status = 'open'")
            .delete()
            .await?;
        return Ok(0);
    }
    let required = clearance_required(request_id).await?;
    let pool = TalentPoolOptIn::query()
        .filter(TalentPoolOptIn::org_id.eq(role.org_id))
        .get()
        .await?;

    let org_id = role.org_id;
    let mut kept: Vec<Uuid> = Vec::new();
    for opt_in in pool.iter().filter(|o| state(o, at) == "active") {
        let snapshot = Snapshot {
            skills: opt_in.skills.0.clone(),
            locations: opt_in.locations.0.clone(),
            clearance_level: opt_in.clearance_level.clone(),
            availability: None,
        };
        let Some(fit) = fit(&role.skills.0, role.location.as_deref(), required.as_deref(), &snapshot) else {
            continue;
        };
        let (opt_in_id, score, met, skills) = (opt_in.id, fit.score, fit.clearance_met, Json(fit.matched_skills));
        db::query!(
            "INSERT INTO talent_pool_suggestions (org_id, request_id, opt_in_id, score, matched_skills, clearance_met)
             VALUES ({org_id}, {request_id}, {opt_in_id}, {score}, {skills}, {met})
             ON CONFLICT (request_id, opt_in_id) DO UPDATE SET score = EXCLUDED.score, matched_skills = EXCLUDED.matched_skills,
               clearance_met = EXCLUDED.clearance_met, updated_at = now()
             WHERE talent_pool_suggestions.status = 'open'"
        )
        .insert()
        .await?;
        kept.push(opt_in_id);
    }

    if kept.is_empty() {
        db::query!("DELETE FROM talent_pool_suggestions WHERE request_id = {request_id} AND status = 'open'")
            .delete()
            .await?;
    } else {
        db::query!(
            "DELETE FROM talent_pool_suggestions WHERE request_id = {request_id} AND status = 'open' AND opt_in_id NOT IN ({...kept})"
        )
        .delete()
        .await?;
    }
    Ok(kept.len())
}

/// One suggestion as a recruiter sees it: only the shared snapshot, never a name or address.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub id: Uuid,
    pub score: i32,
    pub matched_skills: Vec<String>,
    pub shared_skills: Vec<String>,
    pub shared_locations: Vec<String>,
    pub clearance_level: Option<String>,
    pub clearance_required: Option<String>,
    pub clearance_met: Option<bool>,
    pub availability: Option<String>,
    pub last_applied_at: Option<Timestamp>,
    pub why: String,
}

fn clearance_label(code: &str) -> String {
    match code {
        "none" => "no clearance".into(),
        "baseline" => "Baseline".into(),
        "tspa" => "TS-PA".into(),
        other => other.to_uppercase(),
    }
}

/// The plain-English reason a suggestion appears, so a recruiter can judge it rather than trust it.
pub fn explain(fit: &Fit, role_skill_count: usize, clearance: Option<&str>, required: Option<&str>) -> String {
    let mut parts = vec![format!(
        "Applied to your organisation before and asked to be kept in mind for future roles. Shares {} of this role's {} skills ({}).",
        fit.matched_skills.len(),
        role_skill_count,
        fit.matched_skills.join(", ")
    )];
    match (fit.clearance_met, required) {
        (Some(true), Some(required)) => parts.push(format!(
            "Shared clearance {} meets the {} requirement.",
            clearance_label(clearance.unwrap_or("none")),
            clearance_label(required)
        )),
        (Some(false), Some(required)) => parts.push(format!(
            "Shared clearance ({}) is below the {} requirement.",
            clearance_label(clearance.unwrap_or("none")),
            clearance_label(required)
        )),
        _ => {}
    }
    parts.join(" ")
}

async fn manageable_role(ctx: &OrgContext, request_id: Uuid) -> laravel::Result<JobRequest> {
    if !ctx.can(Permission::RequestsCreate) {
        return Err(Denied::PermissionDenied.into());
    }
    JobRequest::find(request_id)
        .await?
        .filter(|r| r.org_id == ctx.org_id && can_manage_request(ctx, &r.created_by))
        .ok_or_else(|| laravel::abort_with(404, "Request not found."))
}

/// On-demand refresh from the role page.
pub async fn refresh_for(ctx: &OrgContext, request_id: Uuid) -> laravel::Result<usize> {
    manageable_role(ctx, request_id).await?;
    refresh_suggestions(request_id).await
}

/// The open suggestions for a role, best first, recorded as shown to this recruiter.
pub async fn suggestions_for(ctx: &OrgContext, request_id: Uuid) -> laravel::Result<Vec<Suggestion>> {
    let role = manageable_role(ctx, request_id).await?;
    let (org, at) = (ctx.org_id, now());
    let required = clearance_required(request_id).await?;
    let rows = db::query!(
        "SELECT s.id, s.score, s.matched_skills, s.clearance_met, p.skills, p.locations, p.clearance_level, p.availability,
                (SELECT max(coalesce(sub.submitted_at, sub.created_at)) FROM submissions sub JOIN requests rr ON rr.id = sub.request_id
                  WHERE sub.candidate_account_id = p.candidate_account_id AND rr.org_id = {org} AND sub.status <> 'started') AS last_applied_at
         FROM talent_pool_suggestions s JOIN talent_pool_opt_ins p ON p.id = s.opt_in_id
         WHERE s.request_id = {request_id} AND s.org_id = {org} AND p.org_id = {org} AND s.status = 'open'
           AND p.revoked_at IS NULL AND p.expired_at IS NULL AND p.expires_at > {at}
         ORDER BY s.clearance_met DESC NULLS LAST, s.score DESC, last_applied_at DESC NULLS LAST"
    )
    .select()
    .await?;

    let mut suggestions = Vec::new();
    for r in &rows {
        let fit = Fit {
            score: r.try_get("score")?,
            matched_skills: r.try_get::<Json<Vec<String>>>("matched_skills")?.0,
            clearance_met: r.try_get("clearance_met")?,
        };
        let clearance: Option<String> = r.try_get("clearance_level")?;
        suggestions.push(Suggestion {
            id: r.try_get("id")?,
            why: explain(&fit, role.skills.0.len(), clearance.as_deref(), required.as_deref()),
            score: fit.score,
            clearance_met: fit.clearance_met,
            matched_skills: fit.matched_skills,
            shared_skills: r.try_get::<Json<Vec<String>>>("skills")?.0,
            shared_locations: r.try_get::<Json<Vec<String>>>("locations")?.0,
            clearance_level: clearance,
            clearance_required: required.clone(),
            availability: r.try_get("availability")?,
            last_applied_at: r.try_get("last_applied_at")?,
        });
    }

    let ids: Vec<Uuid> = suggestions.iter().map(|s| s.id).collect();
    if !ids.is_empty() {
        db::query!("UPDATE talent_pool_suggestions SET shown_at = {at} WHERE id IN ({...ids}) AND shown_at IS NULL")
            .update()
            .await?;
    }
    Ok(suggestions)
}

/// The role page's pool panel and its "invite before advertising" nudge.
pub async fn for_role(ctx: &OrgContext, request_id: Uuid) -> laravel::Result<Value> {
    let suggestions = suggestions_for(ctx, request_id).await?;
    let sent: i64 = db::query!("SELECT count(*) FROM access_tokens WHERE request_id = {request_id}")
        .scalar()
        .await?
        .unwrap_or(0);
    Ok(json!({
        "suggestions": suggestions,
        "nudge": !suggestions.is_empty() && sent == 0,
        "clearanceRequired": clearance_required(request_id).await?,
    }))
}

/// Records the clearance a role needs, so suggestions can show the candidate's against it.
pub async fn set_clearance_requirement(
    ctx: &OrgContext,
    request_id: Uuid,
    level: Option<String>,
) -> laravel::Result<()> {
    let level = level.map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty());
    if level.as_deref().is_some_and(|l| !CLEARANCE_ORDER.contains(&l)) {
        return Err(invalid("Choose a supported clearance level."));
    }
    manageable_role(ctx, request_id).await?;
    db::transaction(async |_| {
        db::query!("UPDATE requests SET clearance_required = {level} WHERE id = {request_id}")
            .update()
            .await?;
        RefreshPoolSuggestions { request_id }.dispatch().await?;
        Ok(())
    })
    .await
}

async fn open_suggestion(ctx: &OrgContext, suggestion_id: Uuid) -> laravel::Result<db::AnyRow> {
    if !ctx.can(Permission::RequestsCreate) {
        return Err(Denied::PermissionDenied.into());
    }
    let (org, at) = (ctx.org_id, now());
    let row = db::query!(
        "SELECT s.request_id, s.status, r.created_by, u.email,
                (p.revoked_at IS NULL AND p.expired_at IS NULL AND p.expires_at > {at}) AS active
         FROM talent_pool_suggestions s JOIN talent_pool_opt_ins p ON p.id = s.opt_in_id
         JOIN requests r ON r.id = s.request_id JOIN candidate_accounts c ON c.id = p.candidate_account_id
         JOIN \"user\" u ON u.id = c.user_id
         WHERE s.id = {suggestion_id} AND s.org_id = {org} AND r.org_id = {org} AND p.org_id = {org}"
    )
    .select_one()
    .await?
    .filter(|r| {
        r.try_get::<String>("created_by")
            .is_ok_and(|by| can_manage_request(ctx, &by))
    })
    .ok_or_else(|| laravel::abort_with(404, "Suggestion not found."))?;
    if row.try_get::<String>("status")? != "open" {
        return Err(laravel::abort_with(409, "This suggestion was already actioned."));
    }
    if !row.try_get::<bool>("active")? {
        return Err(laravel::abort_with(
            409,
            "This person is no longer in your talent pool.",
        ));
    }
    Ok(row)
}

/// Sends the role's secure link through the usual send flow. The address is resolved here and
/// never shown to the recruiter, as with discovery handles.
pub async fn invite(ctx: &OrgContext, suggestion_id: Uuid) -> laravel::Result<Uuid> {
    let row = open_suggestion(ctx, suggestion_id).await?;
    let (request_id, email): (Uuid, String) = (row.try_get("request_id")?, row.try_get("email")?);
    requests::send(ctx, request_id, Recipient::Email(email.clone()), None).await?;

    let email = email.trim().to_lowercase();
    let token: Option<Uuid> = db::query!(
        "SELECT id FROM access_tokens WHERE request_id = {request_id} AND recipient_email = {email} ORDER BY created_at DESC LIMIT 1"
    )
    .scalar()
    .await?;
    let (by, at) = (&ctx.user_id, now());
    db::query!(
        "UPDATE talent_pool_suggestions SET status = 'invited', access_token_id = {token}, decided_by = {by}, decided_at = {at}, updated_at = {at}
         WHERE id = {suggestion_id} AND status = 'open'"
    )
    .update()
    .await?;
    audit_org(ctx, "talent_pool.invited", suggestion_id).await?;
    Ok(request_id)
}

/// "Not for this role": hides the suggestion for this role only.
pub async fn dismiss(ctx: &OrgContext, suggestion_id: Uuid) -> laravel::Result<Uuid> {
    let row = open_suggestion(ctx, suggestion_id).await?;
    let (by, at) = (&ctx.user_id, now());
    db::query!(
        "UPDATE talent_pool_suggestions SET status = 'dismissed', decided_by = {by}, decided_at = {at}, updated_at = {at}
         WHERE id = {suggestion_id} AND status = 'open'"
    )
    .update()
    .await?;
    audit_org(ctx, "talent_pool.dismissed", suggestion_id).await?;
    row.try_get("request_id")
}

// --- Expiry -------------------------------------------------------------------------------------

/// Ends grants whose term has run out. Returns how many lapsed.
pub async fn expire_lapsed() -> laravel::Result<usize> {
    let at = now();
    let lapsed = db::query!(
        "UPDATE talent_pool_opt_ins SET expired_at = {at}, updated_at = {at}
         WHERE revoked_at IS NULL AND expired_at IS NULL AND expires_at <= {at} RETURNING id, org_id"
    )
    .select()
    .await?;
    for row in &lapsed {
        let (id, org_id): (Uuid, Uuid) = (row.try_get("id")?, row.try_get("org_id")?);
        db::query!("DELETE FROM talent_pool_suggestions WHERE opt_in_id = {id} AND status = 'open'")
            .delete()
            .await?;
        audit::record(
            Entry::new(
                ActorType::System,
                None,
                "talent_pool.expired",
                "talent_pool_opt_in",
                Some(&id.to_string()),
            )
            .org(org_id),
        )
        .await?;
    }
    Ok(lapsed.len())
}

/// Current grants within the reminder window that have not been reminded this term.
pub async fn due_reminders() -> laravel::Result<Vec<Uuid>> {
    let at = now();
    let soon = at.checked_add(REMINDER_WINDOW).unwrap_or(at);
    db::query!(
        "SELECT id FROM talent_pool_opt_ins
         WHERE revoked_at IS NULL AND expired_at IS NULL AND reminder_sent_at IS NULL AND expires_at > {at} AND expires_at <= {soon}"
    )
    .select()
    .await?
    .iter()
    .map(|r| r.try_get("id"))
    .collect()
}

// --- Metrics ------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    pub pool_size: i64,
    pub suggestions_shown: i64,
    pub invites_sent: i64,
    pub invites_applied: i64,
}

/// Pool size is organisation-wide; the rest follow the caller's visible roles, as the report does.
pub async fn metrics(ctx: &OrgContext) -> laravel::Result<Metrics> {
    let (org, user, all, at) = (ctx.org_id, &ctx.user_id, ctx.can(Permission::SubmissionsViewAll), now());
    let pool_size = db::query!(
        "SELECT count(*) FROM talent_pool_opt_ins WHERE org_id = {org} AND revoked_at IS NULL AND expired_at IS NULL AND expires_at > {at}"
    )
    .scalar::<i64>()
    .await?
    .unwrap_or(0);
    let row = db::query!(
        "SELECT count(*) FILTER (WHERE s.shown_at IS NOT NULL) AS shown,
                count(*) FILTER (WHERE s.status = 'invited') AS invited,
                count(*) FILTER (WHERE s.status = 'invited' AND EXISTS (
                    SELECT 1 FROM submissions sub WHERE sub.access_token_id = s.access_token_id AND sub.status <> 'started')) AS applied
         FROM talent_pool_suggestions s JOIN requests r ON r.id = s.request_id
         WHERE s.org_id = {org} AND r.org_id = {org} AND ({all} OR r.created_by = {user})"
    )
    .select_one()
    .await?;
    let count = |column: &str| row.as_ref().and_then(|r| r.try_get::<i64>(column).ok()).unwrap_or(0);

    Ok(Metrics {
        pool_size,
        suggestions_shown: count("shown"),
        invites_sent: count("invited"),
        invites_applied: count("applied"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn fit_uses_only_the_shared_snapshot() {
        let role = strings(&["Rust", "Postgres", "Kubernetes"]);
        let snapshot = Snapshot {
            skills: strings(&["rust", "postgres"]),
            locations: strings(&["Canberra"]),
            clearance_level: Some("nv1".into()),
            availability: None,
        };

        let fit = fit(&role, Some("Canberra ACT"), Some("nv2"), &snapshot).expect("fits");
        assert_eq!(fit.score, 67);
        assert_eq!(fit.matched_skills, strings(&["Rust", "Postgres"]));
        assert_eq!(fit.clearance_met, Some(false));
        assert!(explain(&fit, 3, Some("nv1"), Some("nv2")).contains("below the NV2 requirement"));

        assert!(super::fit(&role, Some("Perth WA"), None, &snapshot).is_none());
        let one = Snapshot {
            skills: strings(&["rust"]),
            ..snapshot.clone()
        };
        assert!(super::fit(&role, Some("Canberra"), None, &one).is_none());
        assert_eq!(
            super::fit(&role, Some("Canberra"), Some("none"), &snapshot).map(|f| f.clearance_met),
            Some(None)
        );
    }

    #[test]
    fn snapshots_are_validated() {
        let ok = Snapshot {
            skills: strings(&["rust"]),
            ..Snapshot::default()
        };
        assert!(validate(&ok).is_ok());
        assert!(validate(&Snapshot::default()).is_err());
        assert!(
            validate(&Snapshot {
                clearance_level: Some("secret".into()),
                ..ok.clone()
            })
            .is_err()
        );
        assert!(
            validate(&Snapshot {
                availability: Some("whenever".into()),
                ..ok
            })
            .is_err()
        );
    }
}
