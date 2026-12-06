//! Roles on the dashboard: the new-role form, the role page, and its actions.

use laravel::db::{self, Json as JsonColumn};
use laravel::http::UploadedFile;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::json;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::fields::{self, DEFAULT_REQUEST_FIELD_KEYS, ROLE_REQUEST_FIELD_KEYS};
use crate::domain::requests::{self, NewRequest, Recipient, TemplateDefinition};
use crate::domain::review::can_manage_request;
use crate::domain::signals;
use crate::domain::triage::{self, TriageFilter};
use crate::http::handlers::api_documents::{self, Kind};
use crate::http::handlers::rfq;
use crate::http::shell;
use crate::models::{JobRequest, MustHaveKind, User, ViewMode};

#[laravel::query]
pub struct NewQuery {
    pub template: Option<Uuid>,
}

pub async fn create(Authenticated(user): Authenticated<User>, Query(query): Query<NewQuery>) -> laravel::Result<Page> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    let org = ctx.org_id;
    let templates =
        db::query!("SELECT id, name, definition FROM request_templates WHERE org_id = {org} ORDER BY created_at DESC")
            .select()
            .await?
            .iter()
            .map(|r| {
                Ok(json!({
                    "id": r.try_get::<Uuid>("id")?,
                    "name": r.try_get::<String>("name")?,
                    "definition": r.try_get::<JsonColumn<TemplateDefinition>>("definition")?.0,
                }))
            })
            .collect::<laravel::Result<Vec<_>>>()?;
    let selected = query
        .template
        .and_then(|id| templates.iter().find(|t| t["id"] == json!(id)).cloned());
    let role_fields: Vec<_> = ROLE_REQUEST_FIELD_KEYS
        .iter()
        .filter_map(|k| fields::definition(k))
        .collect();

    Ok(inertia::render(
        "dashboard/roles/Create",
        props! {
            shell => shell::org(&ctx),
            templates => templates,
            selected => selected,
            canManageTemplates => ctx.can(Permission::TemplatesManage),
            roleFields => role_fields,
            defaultKeys => DEFAULT_REQUEST_FIELD_KEYS,
            apsLevels => crate::domain::rfq::APS_LEVELS,
        },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct StoreRole {
    #[validate(required, max_length(200))]
    pub title: String,
    #[validate(max_length(10000))]
    pub description: Option<String>,
    #[validate(max_length(2000))]
    pub skills: Option<String>,
    #[validate(max_length(120))]
    pub location: Option<String>,
    pub employment_type: Option<String>,
    pub work_arrangement: Option<String>,
    pub salary_period: Option<String>,
    pub salary_min: Option<i32>,
    pub salary_max: Option<i32>,
    pub jd_view_mode: Option<ViewMode>,
    pub nda_view_mode: Option<ViewMode>,
    pub consent_purpose: Option<String>,
    pub expires_at: Option<String>,
    pub listed: Option<String>,
    pub save_as_template: Option<String>,
    #[validate(max_length(64))]
    pub opportunity_ref: Option<String>,
    pub representation_required: Option<String>,
    #[validate(required, min_items(1))]
    pub fields: Vec<String>,
    pub jd: Option<UploadedFile>,
    pub nda: Option<UploadedFile>,
    pub is_rfq: Option<String>,
    #[validate(max_length(50000))]
    pub rfq: Option<String>,
}

fn blank(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// A date-only expiry means the end of that day, UTC.
fn parse_expiry(raw: Option<String>) -> laravel::Result<Option<Timestamp>> {
    let Some(raw) = blank(raw) else { return Ok(None) };
    let full = if raw.len() == 10 {
        format!("{raw}T23:59:59Z")
    } else {
        raw
    };
    full.parse()
        .map(Some)
        .map_err(|_| laravel::abort_with(422, "Invalid expiry date."))
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<StoreRole>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    let rfq_details = match (form.is_rfq.is_some(), form.rfq.as_deref()) {
        (true, Some(raw)) => Some(rfq::parse_form(raw)?),
        (true, None) => {
            return Err(laravel::abort_with(
                422,
                "Add the RFQ details or untick the RFQ toggle.",
            ));
        }
        (false, _) => None,
    };

    let input = NewRequest {
        title: form.title,
        description: blank(form.description),
        location: blank(form.location),
        employment_type: blank(form.employment_type),
        work_arrangement: blank(form.work_arrangement),
        salary_min: form.salary_min,
        salary_max: form.salary_max,
        salary_period: blank(form.salary_period),
        skills: form.skills.unwrap_or_default().split(',').map(str::to_owned).collect(),
        consent_purpose: blank(form.consent_purpose),
        listed: form.listed.is_some(),
        jd_view_mode: form.jd_view_mode,
        expires_at: parse_expiry(form.expires_at)?,
        field_keys: form.fields,
        include_defaults: Some(false),
        opportunity_ref: form.opportunity_ref,
        representation_required: form.representation_required.is_some(),
    };
    let request_id = requests::create(&ctx, input.clone()).await?;
    if let Some(details) = rfq_details {
        crate::domain::rfq::save(&ctx, request_id, details).await?;
    }

    // Uploads go through the same path as the REST API, so the JD and NDA are sniffed, sealed,
    // and linked one at a time after the role exists.
    for (kind, file) in [(Kind::Jd, form.jd), (Kind::Nda, form.nda)] {
        if let Some(file) = file {
            let bytes = file.bytes().await.map_err(laravel::Error::from)?;
            if !bytes.is_empty() {
                api_documents::store(&ctx, request_id, kind, file.client_name(), bytes).await?;
            }
        }
    }
    let nda_mode = form.nda_view_mode.unwrap_or(ViewMode::ViewOnly);
    db::query!("UPDATE requests SET nda_view_mode = {nda_mode} WHERE id = {request_id}")
        .update()
        .await?;

    if form.save_as_template.is_some() {
        requests::save_template(&ctx, &input).await?;
    }
    inertia::flash("toast", "Role created.")?;
    Ok(Redirect::to(format!("/dashboard/requests/{request_id}")))
}

#[laravel::query]
pub struct ShowQuery {
    pub triage: Option<TriageFilter>,
}

pub async fn show(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Query(query): Query<ShowQuery>,
) -> laravel::Result<Page> {
    let (ctx, vault) = guards::require_unlocked_org(Some(&user), None).await?;
    let role = JobRequest::find(id)
        .await?
        .filter(|r| r.org_id == ctx.org_id && can_manage_request(&ctx, &r.created_by))
        .ok_or_else(|| laravel::abort(404))?;

    let fields = db::query!(
        "SELECT id, key, label, sensitive, required FROM request_fields WHERE request_id = {id} ORDER BY sort_order"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(json!({
            "id": r.try_get::<Uuid>("id")?, "key": r.try_get::<String>("key")?, "label": r.try_get::<String>("label")?,
            "sensitive": r.try_get::<bool>("sensitive")?, "required": r.try_get::<bool>("required")?,
        }))
    })
    .collect::<laravel::Result<Vec<_>>>()?;

    let rfq = match crate::domain::rfq::find(&ctx, id).await? {
        Some(detail) => Some(crate::domain::rfq::present(
            &detail,
            crate::domain::rfq::slots_used(id).await?,
        )?),
        None => None,
    };

    let rows = db::query!(
        "SELECT id, status, responder_email, submitted_at, purged_at FROM submissions WHERE request_id = {id} ORDER BY created_at DESC"
    )
    .select()
    .await?;
    // Only submitted, unpurged applications have answers to triage...
    let reviewable: Vec<Uuid> = rows
        .iter()
        .filter(|r| {
            r.try_get::<String>("status").is_ok_and(|s| s != "started")
                && r.try_get::<Option<Timestamp>>("purged_at").is_ok_and(|p| p.is_none())
        })
        .filter_map(|r| r.try_get("id").ok())
        .collect();
    let triaged = triage::evaluate(&role, &reviewable, &vault.crk).await?;
    let signal_counts = signals::open_counts(ctx.org_id, &reviewable).await?;
    let filter = query.triage.unwrap_or(TriageFilter::All);
    let tally = |f: TriageFilter| triaged.values().filter(|t| t.passes(f)).count();
    let triage_counts =
        json!({ "all": rows.len(), "meets": tally(TriageFilter::Meets), "missing": tally(TriageFilter::Missing) });

    let submissions = rows
        .iter()
        .map(|r| {
            let id: Uuid = r.try_get("id")?;
            Ok((
                id,
                json!({
                    "id": id, "status": r.try_get::<String>("status")?,
                    "responderEmail": r.try_get::<Option<String>>("responder_email")?,
                    "submittedAt": r.try_get::<Option<Timestamp>>("submitted_at")?,
                    "purged": r.try_get::<Option<Timestamp>>("purged_at")?.is_some(),
                    "triage": triaged.get(&id),
                    "openSignals": signal_counts.get(&id).copied().unwrap_or(0),
                }),
            ))
        })
        .collect::<laravel::Result<Vec<_>>>()?
        .into_iter()
        .filter(|(id, _)| filter == TriageFilter::All || triaged.get(id).is_some_and(|t| t.passes(filter)))
        .map(|(_, row)| row)
        .collect::<Vec<_>>();

    let must_haves = triage::must_haves(role.id).await?;
    let asks_clearance = fields.iter().any(|f| f["key"] == triage::CLEARANCE_FIELD);
    let clearance_options = if asks_clearance {
        triage::clearance_ladder(ctx.org_id).await?
    } else {
        Vec::new()
    };

    let deliveries = db::query!(
        "SELECT d.id, d.access_token_id, d.channel, d.recipient, d.status,
                t.revoked_at IS NOT NULL AS revoked, t.consumed_at IS NOT NULL AS consumed
         FROM deliveries d LEFT JOIN access_tokens t ON t.id = d.access_token_id
         WHERE d.request_id = {id} ORDER BY d.created_at DESC"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(json!({
            "id": r.try_get::<Uuid>("id")?, "accessTokenId": r.try_get::<Uuid>("access_token_id")?,
            "channel": r.try_get::<String>("channel")?, "recipient": r.try_get::<String>("recipient")?,
            "status": r.try_get::<String>("status")?,
            "revoked": r.try_get::<Option<bool>>("revoked")?.unwrap_or(false),
            "consumed": r.try_get::<Option<bool>>("consumed")?.unwrap_or(false),
        }))
    })
    .collect::<laravel::Result<Vec<_>>>()?;

    let pool = if ctx.can(Permission::RequestsCreate) {
        Some(crate::domain::talent_pool::for_role(&ctx, id).await?)
    } else {
        None
    };

    Ok(inertia::render(
        "dashboard/roles/Show",
        props! {
            shell => shell::org(&ctx),
            role => json!({
                "id": role.id, "title": role.title, "status": role.status, "location": role.location,
                "employmentType": role.employment_type, "workArrangement": role.work_arrangement,
                "salaryMin": role.salary_min, "salaryMax": role.salary_max, "salaryPeriod": role.salary_period,
                "expiresAt": role.expires_at, "listed": role.listed,
                "opportunityRef": role.opportunity_ref, "representationRequired": role.representation_required,
            }),
            fields => fields,
            submissions => submissions,
            deliveries => deliveries,
            canSend => ctx.can(Permission::RequestsCreate),
            canExport => ctx.can(Permission::ExportData),
            rfq => rfq,
            apsLevels => crate::domain::rfq::APS_LEVELS,
            talentPool => pool,
            clearance => crate::domain::clearance::requirement(&role),
            triageFilter => filter,
            triageCounts => triage_counts,
            mustHaves => json!({
                "minClearance": must_haves.iter().find(|m| m.kind == MustHaveKind::MinClearance).map(|m| m.value.clone()),
            }),
            clearanceOptions => clearance_options,
        },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct SendLink {
    #[transform(lowercase)]
    #[validate(required, email)]
    pub recipient_email: String,
    #[validate(max_length(20))]
    pub recipient_phone: Option<String>,
}

pub async fn send(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<SendLink>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    let phone = blank(form.recipient_phone);
    if phone
        .as_deref()
        .is_some_and(|p| !p.starts_with('+') || !p[1..].chars().all(|c| c.is_ascii_digit()))
    {
        return Err(laravel::abort_with(
            422,
            "Enter the mobile number in E.164 format, like +61400000000.",
        ));
    }
    requests::send(&ctx, id, Recipient::Email(form.recipient_email), phone.as_deref()).await?;
    inertia::flash("toast", "Queued. The secure link is on its way.")?;
    Ok(Redirect::back())
}

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateStatus {
    #[validate(required)]
    pub status: String,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<UpdateStatus>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    requests::set_status(&ctx, id, &form.status).await?;
    inertia::flash("toast", "Role status updated.")?;
    Ok(Redirect::back())
}

pub async fn revoke_link(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    requests::revoke_link(&ctx, id).await?;
    inertia::flash("toast", "Secure link revoked.")?;
    Ok(Redirect::back())
}

pub async fn destroy_template(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::TemplatesManage)).await?;
    requests::delete_template(&ctx, id).await?;
    inertia::flash("toast", "Template deleted.")?;
    Ok(Redirect::to("/dashboard/requests/new"))
}
