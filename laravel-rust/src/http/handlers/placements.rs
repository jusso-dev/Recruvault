//! Placement compliance records: the organisation's placements with the licence register, one
//! placement's record, and its edits.

use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::civil::Date;
use serde_json::json;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::domain::placements::{self, LICENSING_SCHEMES, PlacementInput, parse_basis_points, parse_cents};
use crate::http::{RequestMeta, shell};
use crate::models::{ActorType, AuState, EngagementType, RateUnit, SjspStatus, User};

fn schemes() -> serde_json::Value {
    LICENSING_SCHEMES
        .iter()
        .map(|s| json!({ "state": s.state, "code": s.state.code(), "licenceRequired": s.licence_required, "authority": s.authority }))
        .collect()
}

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), None).await?;
    placements::require_viewer(&ctx)?;
    let today = placements::today();

    let rows: Vec<serde_json::Value> = placements::visible(&ctx)
        .await?
        .iter()
        .map(|item| {
            let mut row = placements::summary_json(&item.placement);
            row["roleTitle"] = json!(item.role_title);
            row["requestId"] = json!(item.request_id);
            row["candidate"] = json!(item.candidate);
            row["active"] = json!(placements::is_active(&item.placement, today));
            row
        })
        .collect();
    let register: Vec<serde_json::Value> = placements::register(ctx.org_id)
        .await?
        .iter()
        .map(|l| {
            json!({
                "id": l.id, "state": l.state, "code": l.state.code(), "licenceNumber": l.licence_number,
                "expiresOn": l.expires_on, "daysLeft": placements::days_between(today, l.expires_on),
            })
        })
        .collect();

    Ok(inertia::render(
        "dashboard/placements/Index",
        props! {
            shell => shell::org(&ctx),
            placements => rows,
            register => register,
            schemes => schemes(),
            alerts => placements::alerts(&ctx).await?,
            canManageLicences => placements::can_manage_licences(&ctx),
            canExport => placements::can_export(&ctx),
        },
    ))
}

pub async fn show(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Page> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), None).await?;
    let access = placements::load(&ctx, id).await?;
    let steps = placements::steps_for(id).await?;
    let register: Vec<serde_json::Value> = placements::register(ctx.org_id)
        .await?
        .iter()
        .map(|l| json!({ "state": l.state, "licenceNumber": l.licence_number, "expiresOn": l.expires_on }))
        .collect();

    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            "placement.viewed",
            "placement",
            Some(&id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await?;

    let candidate_linked = access.submission.candidate_account_id.is_some();
    let submission_id = access.submission.id;
    let timesheets_enabled =
        db::query!("SELECT 1 AS found FROM timesheet_setups WHERE submission_id = {submission_id}")
            .select_one()
            .await?
            .is_some();
    Ok(inertia::render(
        "dashboard/placements/Show",
        props! {
            shell => shell::org(&ctx),
            placement => placements::summary_json(&access.placement),
            steps => steps,
            roleTitle => access.request.title.clone(),
            requestId => access.request.id,
            candidate => access.submission.responder_email.clone(),
            candidateLinked => candidate_linked,
            timesheetsEnabled => timesheets_enabled,
            canViewTimesheets => ctx.can(Permission::ExportData),
            register => register,
            schemes => schemes(),
            today => placements::today(),
            canEdit => access.can_edit,
        },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct PlacementForm {
    pub engagement_type: Option<EngagementType>,
    pub start_date: Option<Date>,
    pub end_date: Option<Date>,
    pub work_state: Option<AuState>,
    #[validate(max_length(64))]
    pub labour_hire_licence: Option<String>,
    pub sjsp_applies: Option<SjspStatus>,
    #[validate(max_length(120))]
    pub sjsp_order_ref: Option<String>,
    pub rate_unit: Option<RateUnit>,
    #[validate(max_length(20))]
    pub pay_rate: Option<String>,
    #[validate(max_length(20))]
    pub charge_rate: Option<String>,
    #[validate(max_length(20))]
    pub salary: Option<String>,
    #[validate(max_length(8))]
    pub fee_percent: Option<String>,
}

fn amount<T>(raw: Option<&str>, parse: fn(&str) -> Option<T>, what: &str) -> laravel::Result<Option<T>> {
    raw.map(|value| parse(value).ok_or_else(|| laravel::abort_with(400, format!("Enter the {what} as a number."))))
        .transpose()
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<PlacementForm>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), None).await?;
    let input = PlacementInput {
        engagement_type: form.engagement_type,
        start_date: form.start_date,
        end_date: form.end_date,
        work_state: form.work_state,
        labour_hire_licence: form.labour_hire_licence,
        sjsp_applies: form.sjsp_applies,
        sjsp_order_ref: form.sjsp_order_ref,
        rate_unit: form.rate_unit,
        pay_rate_cents: amount(form.pay_rate.as_deref(), parse_cents, "pay rate")?,
        charge_rate_cents: amount(form.charge_rate.as_deref(), parse_cents, "charge rate")?,
        salary_cents: amount(form.salary.as_deref(), parse_cents, "salary")?,
        fee_basis_points: amount(form.fee_percent.as_deref(), parse_basis_points, "fee percentage")?,
    };
    placements::update(&ctx, id, input).await?;
    inertia::flash("toast", "Placement record saved.")?;
    Ok(Redirect::back())
}
