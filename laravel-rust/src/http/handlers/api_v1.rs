//! `/api/v1`: roles, invitations, submissions, matching, and the job seeker's own record.

use laravel::db::{self, Json as JsonColumn};
use laravel::prelude::*;
use laravel::str::Uuid;
use serde::Deserialize;
use serde_json::json;

use crate::access::rbac::Permission;
use crate::api::{self, ApiResult, IntoApi, bad_request, created, ok};
use crate::audit::{self, Entry};
use crate::crypto::keys::KeyMaterial;
use crate::domain::fields::status_label;
use crate::domain::matching::{self, Profile};
use crate::domain::references;
use crate::domain::representation;
use crate::domain::requests::{self as roles, NewRequest, Recipient};
use crate::domain::review::can_manage_request;
use crate::domain::signals;
use crate::domain::triage::{self, TriageFilter};
use crate::domain::wallet;
use crate::models::{ActorType, Submission, ViewMode};

fn body<T: for<'de> Deserialize<'de>>(value: serde_json::Value) -> Result<T, Response> {
    serde_json::from_value(value).map_err(|_| bad_request("Invalid JSON body."))
}

fn parse_id(raw: &str, what: &str) -> Result<Uuid, Response> {
    raw.parse()
        .map_err(|_| api::error_response(laravel::abort_with(404, format!("{what} not found."))))
}

// --- Roles --------------------------------------------------------------------------------

pub async fn list_roles(request: Request) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::RequestsCreate), "roles:read")
        .await
        .api()?;
    let (org_id, user_id, all) = (
        caller.ctx.org_id,
        &caller.ctx.user_id,
        caller.ctx.can(Permission::SubmissionsViewAll),
    );
    let rows = db::query!(
        "SELECT id, title, location, employment_type, work_arrangement, salary_min, salary_max, salary_period, skills, status, listed, expires_at, created_at,
                opportunity_ref, representation_required
         FROM requests WHERE org_id = {org_id} AND ({all} OR created_by = {user_id}) ORDER BY created_at DESC"
    )
    .select()
    .await
    .api()?;

    let roles: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            Ok(json!({
                "id": r.try_get::<Uuid>("id")?, "title": r.try_get::<String>("title")?, "location": r.try_get::<Option<String>>("location")?,
                "employmentType": r.try_get::<Option<String>>("employment_type")?, "workArrangement": r.try_get::<Option<String>>("work_arrangement")?,
                "salaryMin": r.try_get::<Option<i32>>("salary_min")?, "salaryMax": r.try_get::<Option<i32>>("salary_max")?,
                "salaryPeriod": r.try_get::<Option<String>>("salary_period")?, "skills": r.try_get::<JsonColumn<Vec<String>>>("skills")?.0,
                "status": r.try_get::<String>("status")?, "listed": r.try_get::<bool>("listed")?,
                "expiresAt": r.try_get::<Option<laravel::time::Timestamp>>("expires_at")?, "createdAt": r.try_get::<laravel::time::Timestamp>("created_at")?,
                "opportunityRef": r.try_get::<Option<String>>("opportunity_ref")?, "representationRequired": r.try_get::<bool>("representation_required")?,
            }))
        })
        .collect::<laravel::Result<_>>()
        .api()?;

    ok(json!({ "requests": roles }))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CreateRole {
    #[serde(default)]
    title: String,
    description: Option<String>,
    location: Option<String>,
    employment_type: Option<String>,
    work_arrangement: Option<String>,
    salary_min: Option<i32>,
    salary_max: Option<i32>,
    salary_period: Option<String>,
    #[serde(default)]
    skills: Vec<String>,
    consent_purpose: Option<String>,
    #[serde(default)]
    listed: bool,
    jd_view_mode: Option<String>,
    expires_at: Option<laravel::time::Timestamp>,
    #[serde(default)]
    field_keys: Vec<String>,
    include_defaults: Option<bool>,
    opportunity_ref: Option<String>,
    #[serde(default)]
    representation_required: bool,
}

pub async fn create_role(request: Request) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::RequestsCreate), "roles:write")
        .await
        .api()?;
    let input: CreateRole = body(
        request
            .json::<serde_json::Value>()
            .map_err(|_| bad_request("Invalid JSON body."))?,
    )?;

    let id = roles::create(
        &caller.ctx,
        NewRequest {
            title: input.title,
            description: input.description,
            location: input.location,
            employment_type: input.employment_type,
            work_arrangement: input.work_arrangement,
            salary_min: input.salary_min,
            salary_max: input.salary_max,
            salary_period: input.salary_period,
            skills: input.skills,
            consent_purpose: input.consent_purpose,
            listed: input.listed,
            jd_view_mode: Some(if input.jd_view_mode.as_deref() == Some("allow_download") {
                ViewMode::AllowDownload
            } else {
                ViewMode::ViewOnly
            }),
            expires_at: input.expires_at,
            field_keys: input.field_keys,
            include_defaults: Some(input.include_defaults != Some(false)),
            opportunity_ref: input.opportunity_ref,
            representation_required: input.representation_required,
        },
    )
    .await
    .api()?;

    created(json!({ "id": id }))
}

pub async fn show_role(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::RequestsCreate), "roles:read")
        .await
        .api()?;
    let id = parse_id(&id, "Request")?;
    let role = crate::models::JobRequest::find(id)
        .await
        .api()?
        .filter(|r| r.org_id == caller.ctx.org_id && can_manage_request(&caller.ctx, &r.created_by))
        .ok_or_else(|| api::error_response(laravel::abort_with(404, "Request not found.")))?;
    let fields = crate::domain::responses::fields_for(id).await.api()?;

    ok(json!({
        "id": role.id, "title": role.title, "description": role.description, "location": role.location,
        "employmentType": role.employment_type, "workArrangement": role.work_arrangement,
        "salaryMin": role.salary_min, "salaryMax": role.salary_max, "salaryPeriod": role.salary_period,
        "status": role.status, "listed": role.listed, "jdViewMode": role.jd_view_mode, "jdDocumentId": role.jd_document_id,
        "expiresAt": role.expires_at, "createdAt": role.created_at,
        "opportunityRef": role.opportunity_ref, "representationRequired": role.representation_required,
        "fields": fields.iter().map(|f| json!({ "key": f.name, "type": f.kind, "label": f.label, "required": f.required })).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatusBody {
    #[serde(default)]
    status: String,
    #[serde(default)]
    hold_courtesy: bool,
}

/// Changes a role's status, its opportunity reference, or whether representation consent is
/// required. A `null` opportunityRef clears it.
pub async fn update_role(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::RequestsCreate), "roles:write")
        .await
        .api()?;
    let id = parse_id(&id, "Request")?;
    let input: serde_json::Value = request
        .json::<serde_json::Value>()
        .map_err(|_| bad_request("Invalid JSON body."))?;
    let reference = match input.get("opportunityRef") {
        None => None,
        Some(serde_json::Value::Null) => Some(None),
        Some(serde_json::Value::String(raw)) => Some(Some(raw.as_str())),
        Some(_) => return Err(bad_request("opportunityRef must be a string or null.")),
    };
    let required = match input.get("representationRequired") {
        None => None,
        Some(serde_json::Value::Bool(flag)) => Some(*flag),
        Some(_) => return Err(bad_request("representationRequired must be a boolean.")),
    };
    let status = input.get("status").and_then(|s| s.as_str());

    if reference.is_some() || required.is_some() {
        representation::update_settings(&caller.ctx, id, reference, required)
            .await
            .api()?;
    }
    if status.is_some() || (reference.is_none() && required.is_none()) {
        roles::set_status(&caller.ctx, id, status.unwrap_or_default())
            .await
            .api()?;
    }
    let role = crate::models::JobRequest::find(id)
        .await
        .api()?
        .ok_or_else(|| api::error_response(laravel::abort_with(404, "Request not found.")))?;
    ok(json!({
        "id": id, "status": role.status, "opportunityRef": role.opportunity_ref,
        "representationRequired": role.representation_required,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendBody {
    email: Option<String>,
    candidate_handle: Option<String>,
}

pub async fn send_role(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::RequestsCreate), "invitations:send")
        .await
        .api()?;
    let id = parse_id(&id, "Request")?;
    let input: SendBody = body(
        request
            .json::<serde_json::Value>()
            .map_err(|_| bad_request("Invalid JSON body."))?,
    )?;
    let recipient = match (input.email, input.candidate_handle) {
        (Some(email), _) if !email.is_empty() => Recipient::Email(email),
        (_, Some(handle)) if !handle.is_empty() => Recipient::CandidateHandle(handle),
        _ => return Err(bad_request("A valid recipient email or candidateHandle is required.")),
    };
    roles::send(&caller.ctx, id, recipient, None).await.api()?;
    ok(json!({ "ok": true }))
}

/// Metadata, must-have triage and integrity signals; decrypted answers need the review UI.
pub async fn role_submissions(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, None, "submissions:read").await.api()?;
    let id = parse_id(&id, "Request")?;
    let role = crate::models::JobRequest::find(id)
        .await
        .api()?
        .filter(|r| r.org_id == caller.ctx.org_id)
        .ok_or_else(|| api::error_response(laravel::abort_with(404, "Request not found.")))?;
    let own = caller.ctx.can(Permission::SubmissionsViewOwn) && role.created_by == caller.ctx.user_id;
    if !caller.ctx.can(Permission::SubmissionsViewAll) && !own {
        return Err(api::error_response(laravel::abort_with(
            403,
            "Your role cannot view these submissions.",
        )));
    }

    let filter = request
        .query::<TriageQuery>()
        .await
        .ok()
        .and_then(|q| q.triage)
        .unwrap_or(TriageFilter::All);

    let rows = db::query!(
        "SELECT id, status, submitted_at, created_at FROM submissions WHERE request_id = {id} AND purged_at IS NULL ORDER BY created_at DESC"
    )
    .select()
    .await
    .api()?;
    let reviewable: Vec<Uuid> = rows
        .iter()
        .filter(|r| r.try_get::<String>("status").is_ok_and(|s| s != "started"))
        .filter_map(|r| r.try_get("id").ok())
        .collect();
    let triaged = triage::evaluate(&role, &reviewable, &caller.crk).await.api()?;
    let mut flags = signals::summaries(caller.ctx.org_id, &reviewable).await.api()?;

    let mut representations = std::collections::HashMap::new();
    for submission in Submission::query()
        .filter(Submission::request_id.eq(id) & Submission::purged_at.is_null())
        .get()
        .await
        .api()?
    {
        let status = representation::status_for(&submission, &role).await.api()?;
        representations.insert(submission.id, status);
    }

    let submissions: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            let id: Uuid = r.try_get("id")?;
            Ok((
                id,
                json!({
                    "id": id, "status": r.try_get::<String>("status")?,
                    "submittedAt": r.try_get::<Option<laravel::time::Timestamp>>("submitted_at")?,
                    "createdAt": r.try_get::<laravel::time::Timestamp>("created_at")?,
                    "triage": triaged.get(&id),
                    "signals": flags.remove(&id).unwrap_or_default(),
                    "representation": representations.remove(&id),
                }),
            ))
        })
        .collect::<laravel::Result<Vec<_>>>()
        .api()?
        .into_iter()
        .filter(|(id, _)| filter == TriageFilter::All || triaged.get(id).is_some_and(|t| t.passes(filter)))
        .map(|(_, row)| row)
        .collect();

    ok(json!({ "submissions": submissions }))
}

#[laravel::query]
struct TriageQuery {
    triage: Option<TriageFilter>,
}

pub async fn submission_signals(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, None, "submissions:read").await.api()?;
    let id = parse_id(&id, "Submission")?;
    let found = signals::for_submission(&caller.ctx, id).await.api()?;
    ok(json!({ "signals": found }))
}

#[derive(Deserialize)]
struct SignalBody {
    status: crate::models::SignalStatus,
    note: Option<String>,
}

pub async fn update_submission_signal(Params((id, signal)): Params<(String, String)>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::SubmissionsViewOwn), "submissions:write")
        .await
        .api()?;
    let (id, signal) = (parse_id(&id, "Submission")?, parse_id(&signal, "Signal")?);
    let input: SignalBody = body(
        request
            .json::<serde_json::Value>()
            .map_err(|_| bad_request("Invalid JSON body."))?,
    )?;
    signals::review(&caller.ctx, id, signal, input.status, input.note.as_deref())
        .await
        .api()?;
    ok(json!({ "id": signal, "status": input.status }))
}

pub async fn update_submission(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::SubmissionsViewOwn), "submissions:write")
        .await
        .api()?;
    let id = parse_id(&id, "Submission")?;
    let input: StatusBody = body(
        request
            .json::<serde_json::Value>()
            .map_err(|_| bad_request("Invalid JSON body."))?,
    )?;
    let request_id = roles::set_submission_status(&caller.ctx, id, &input.status, input.hold_courtesy)
        .await
        .api()?;
    let (submission, role) = (
        Submission::find(id).await.api()?,
        crate::models::JobRequest::find(request_id).await.api()?,
    );
    let representation = match (submission, role) {
        (Some(submission), Some(role)) => Some(representation::status_for(&submission, &role).await.api()?),
        _ => None,
    };
    ok(json!({ "id": id, "status": input.status, "representation": representation }))
}

/// Referee status and answers for one application. Contact details are never part of it.
pub async fn submission_references(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, None, "references:read").await.api()?;
    let id = parse_id(&id, "Submission")?;
    let material = KeyMaterial::crk(caller.crk);
    let view = references::recruiter_view(&caller.ctx, id, &material).await.api()?;
    ok(json!({
        "submissionId": view["submissionId"], "requested": view["requested"], "requestedAt": view["requestedAt"],
        "referees": view["referees"],
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MatchBody {
    clearance_level: Option<String>,
    #[serde(default)]
    skills: Vec<String>,
    limit: Option<usize>,
}

/// Opted-in candidates matching a role's requirements: opaque handles and match detail only.
pub async fn match_candidates(request: Request) -> ApiResult {
    api::org_caller(&request, Some(Permission::RequestsCreate), "match:read")
        .await
        .api()?;
    let input: MatchBody = body(
        request
            .json::<serde_json::Value>()
            .map_err(|_| bad_request("Invalid JSON body."))?,
    )?;
    let rows = db::query!(
        "SELECT handle, clearance_level, skills, location FROM discovery_profiles WHERE discoverable = true"
    )
    .select()
    .await
    .api()?;
    let profiles: Vec<Profile> = rows
        .iter()
        .map(|r| {
            Ok(Profile {
                handle: r.try_get("handle")?,
                clearance_level: r.try_get("clearance_level")?,
                skills: r.try_get::<JsonColumn<Vec<String>>>("skills")?.0,
                location: r.try_get("location")?,
            })
        })
        .collect::<laravel::Result<_>>()
        .api()?;

    let limit = input.limit.unwrap_or(20).clamp(1, 50);
    ok(json!({ "matches": matching::rank_profiles(&profiles, input.clearance_level.as_deref(), &input.skills, limit) }))
}

// --- The job seeker's own record ------------------------------------------------------------

const CLEARANCE_LEVELS: [&str; 6] = ["", "baseline", "nv1", "nv2", "pv", "tspa"];

pub async fn show_profile(request: Request) -> ApiResult {
    let caller = api::candidate_caller(&request, "profile:read").await.api()?;
    let owner = caller.ctx.candidate_account_id;
    let row = db::query!("SELECT discoverable, clearance_level, skills, location, updated_at FROM discovery_profiles WHERE candidate_account_id = {owner}")
        .select_one()
        .await
        .api()?;

    let profile = match row {
        Some(r) => json!({
            "discoverable": r.try_get::<bool>("discoverable").api()?, "clearanceLevel": r.try_get::<Option<String>>("clearance_level").api()?,
            "skills": r.try_get::<JsonColumn<Vec<String>>>("skills").api()?.0, "location": r.try_get::<Option<String>>("location").api()?,
            "updatedAt": r.try_get::<laravel::time::Timestamp>("updated_at").api()?,
        }),
        None => {
            json!({ "discoverable": false, "clearanceLevel": null, "skills": [], "location": null, "updatedAt": null })
        }
    };
    ok(json!({ "profile": profile }))
}

/// Updates the small discovery profile. Identity, right-to-work and police-check fields are
/// rejected outright.
pub async fn update_profile(request: Request) -> ApiResult {
    let caller = api::candidate_caller(&request, "profile:write").await.api()?;
    let input: serde_json::Value = request
        .json::<serde_json::Value>()
        .map_err(|_| bad_request("Invalid JSON body."))?;
    if ["citizenship", "rightToWork", "policeCheck"]
        .iter()
        .any(|k| input.get(k).is_some())
    {
        return Err(bad_request(
            "Identity, right-to-work, and police-check information is not collected.",
        ));
    }
    let clearance = input
        .get("clearanceLevel")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if !CLEARANCE_LEVELS.contains(&clearance.as_str()) {
        return Err(bad_request("Choose a supported clearance level."));
    }
    let skills = input
        .get("skills")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .map(|s| s.as_str().map(str::to_owned).unwrap_or_else(|| s.to_string()))
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();
    let location = input
        .get("location")
        .and_then(|v| v.as_str())
        .map(|l| l.trim().chars().take(120).collect::<String>());

    wallet::upsert_discovery(
        &caller.ctx,
        wallet::DiscoveryInput {
            discoverable: input.get("discoverable") == Some(&serde_json::Value::Bool(true)),
            clearance_level: Some(clearance),
            location,
            skills,
        },
    )
    .await
    .api()?;

    let actor = caller.ctx.candidate_account_id.to_string();
    audit::record(Entry::new(
        ActorType::Candidate,
        Some(&actor),
        "discovery.api_updated",
        "discovery_profile",
        Some(&actor),
    ))
    .await
    .api()?;
    ok(json!({ "ok": true }))
}

pub async fn my_applications(request: Request) -> ApiResult {
    let caller = api::candidate_caller(&request, "applications:read").await.api()?;
    let owner = caller.ctx.candidate_account_id;
    let rows = db::query!(
        "SELECT s.id, r.id AS role_id, r.title, o.name AS organisation, CASE WHEN s.status = 'declined' AND EXISTS (SELECT 1 FROM courtesy_messages m WHERE m.submission_id = s.id AND m.kind = 'not_progressing' AND m.status = 'scheduled') THEN 'under_review' ELSE s.status END AS status, s.submitted_at, s.updated_at,
                GREATEST(s.updated_at, COALESCE(s.submitted_at, s.created_at),
                  COALESCE((SELECT max(m.sent_at) FROM courtesy_messages m WHERE m.submission_id = s.id AND m.status = 'sent'
                              AND m.kind IN ('in_progress', 'not_progressing')), s.created_at)) AS last_update_at
         FROM submissions s JOIN requests r ON r.id = s.request_id JOIN organisations o ON o.id = r.org_id
         WHERE s.candidate_account_id = {owner} ORDER BY s.updated_at DESC"
    )
    .select()
    .await
    .api()?;
    let applications: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            let status: String = r.try_get("status")?;
            Ok(json!({
                "id": r.try_get::<Uuid>("id")?, "roleId": r.try_get::<Uuid>("role_id")?, "roleTitle": r.try_get::<String>("title")?,
                "organisation": r.try_get::<String>("organisation")?, "statusLabel": status_label(&status), "status": status,
                "submittedAt": r.try_get::<Option<laravel::time::Timestamp>>("submitted_at")?, "updatedAt": r.try_get::<laravel::time::Timestamp>("updated_at")?,
                "lastUpdateAt": r.try_get::<laravel::time::Timestamp>("last_update_at")?,
            }))
        })
        .collect::<laravel::Result<_>>()
        .api()?;

    ok(json!({ "applications": applications }))
}

/// Career-document metadata. File contents stay behind audited browser routes.
pub async fn my_documents(request: Request) -> ApiResult {
    let caller = api::candidate_caller(&request, "documents:read").await.api()?;
    let owner = caller.ctx.candidate_account_id;
    let rows = db::query!(
        "SELECT id, kind, file_name, content_type, scan_status, created_at FROM wallet_documents
         WHERE candidate_account_id = {owner} AND kind IN ('resume', 'cover_letter') ORDER BY created_at DESC"
    )
    .select()
    .await
    .api()?;
    let documents: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            Ok(json!({
                "id": r.try_get::<Uuid>("id")?, "kind": r.try_get::<String>("kind")?, "fileName": r.try_get::<String>("file_name")?,
                "contentType": r.try_get::<String>("content_type")?, "scanStatus": r.try_get::<String>("scan_status")?,
                "createdAt": r.try_get::<laravel::time::Timestamp>("created_at")?,
            }))
        })
        .collect::<laravel::Result<_>>()
        .api()?;

    ok(json!({ "documents": documents }))
}

/// Describes the presented key: kind, scopes and expiry, never key material.
pub async fn my_key(request: Request) -> ApiResult {
    let token = api::keys::bearer(request.header("authorization"))
        .api()?
        .ok_or_else(|| api::error_response(laravel::abort_with(401, api::keys::INVALID)))?;

    if let Ok((ctx, key)) = api::keys::org_caller(&token, None, "roles:read").await {
        let row = db::query!("SELECT name, prefix, expires_at FROM api_keys WHERE id = {key.key_id}")
            .select_one()
            .await
            .api()?
            .expect("key");
        return ok(json!({ "key": {
            "kind": "organisation", "name": row.try_get::<String>("name").api()?, "prefix": row.try_get::<String>("prefix").api()?,
            "scopes": key.scopes, "expiresAt": row.try_get::<Option<laravel::time::Timestamp>>("expires_at").api()?, "role": ctx.role,
        }}));
    }

    let (_, key) = api::keys::candidate_caller(&token, "profile:read").await.api()?;
    let row = db::query!("SELECT name, prefix, expires_at FROM candidate_api_keys WHERE id = {key.key_id}")
        .select_one()
        .await
        .api()?
        .expect("key");
    ok(json!({ "key": {
        "kind": "candidate", "name": row.try_get::<String>("name").api()?, "prefix": row.try_get::<String>("prefix").api()?,
        "scopes": key.scopes, "expiresAt": row.try_get::<Option<laravel::time::Timestamp>>("expires_at").api()?,
    }}))
}

// --- Reports ------------------------------------------------------------------------------

pub async fn recruiter_report(request: Request) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::RequestsCreate), "reports:read")
        .await
        .api()?;
    let data = crate::domain::reports::load(&caller.ctx).await.api()?;
    let mut report = crate::domain::reports::build(&data, laravel::now().into());
    let pool = crate::domain::talent_pool::metrics(&caller.ctx).await.api()?;
    crate::domain::reports::add_talent_pool(&mut report, &pool);
    let courtesy = crate::domain::courtesy::overview(&caller.ctx).await.api()?;
    crate::domain::reports::add_courtesy(&mut report, &courtesy);
    ok(report)
}

// --- Talent pool --------------------------------------------------------------------------

/// Opted-in past applicants who may fit a role. Shared preferences only: no name, address, or
/// handle, so the only way to reach anyone is the audited invite on the role page.
pub async fn pool_suggestions(Params(id): Params<String>, request: Request) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::RequestsCreate), "match:read")
        .await
        .api()?;
    let id = parse_id(&id, "Request")?;
    let pool = crate::domain::talent_pool::for_role(&caller.ctx, id).await.api()?;
    ok(pool)
}

pub async fn my_talent_pool(request: Request) -> ApiResult {
    let caller = api::candidate_caller(&request, "profile:read").await.api()?;
    let opt_ins = crate::domain::talent_pool::list_for_candidate(caller.ctx.candidate_account_id)
        .await
        .api()?;
    ok(json!({ "optIns": opt_ins }))
}

/// The APP 1.7 register, read-only: Recruvault's automation, the organisation's own entries, and
/// the latest generated privacy-policy disclosure.
pub async fn automation_register(request: Request) -> ApiResult {
    let caller = api::org_caller(&request, None, "register:read").await.api()?;
    let org = caller.ctx.org_id;
    let items = crate::domain::automation_register::register(org).await.api()?;
    let disclosure = crate::domain::automation_register::latest_disclosure(org).await.api()?;
    ok(json!({
        "registryVersion": crate::domain::automation::REGISTRY_VERSION,
        "items": items,
        "latestDisclosure": disclosure,
    }))
}
