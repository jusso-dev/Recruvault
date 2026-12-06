//! Placement compliance records: engagement type, state labour hire licensing, Same Job Same Pay,
//! rates and margins in integer cents, scheduled margin step-downs, and the rate summary a
//! contractor can see once the recruiter shares it.
//!
//! Recruiters edit placements on their own roles; owners and admins edit any; compliance reads
//! every placement and edits none; reviewers see none. Cross-tenant misses are 404s.

use std::collections::HashMap;

use laravel::db;
use laravel::model::update;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::access::guards::{Denied, OrgContext};
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::domain::review::can_manage_request;
use crate::http::RequestMeta;
use crate::models::{
    ActorType, AuState, EngagementType, JobRequest, LabourHireLicence, MarginStepStatus, Placement,
    PlacementMarginStep, RateUnit, SjspStatus, Submission,
};

/// A state's labour hire licensing scheme, as at December 2026.
pub struct LicensingScheme {
    pub state: AuState,
    pub licence_required: bool,
    pub authority: &'static str,
}

/// Which states make a labour hire provider hold a licence. Sources: Labour Hire Authority (VIC,
/// Labour Hire Licensing Act 2018), Office of Industrial Relations / Labour Hire Licensing
/// Queensland (Labour Hire Licensing Act 2017), Consumer and Business Services (SA, Labour Hire
/// Licensing Act 2017; every provider since 29 January 2026), and Access Canberra / WorkSafe ACT
/// (Labour Hire Licensing Act 2020). NSW, WA, TAS and the NT have no scheme.
///
/// Schemes change: re-check every authority at least once a year and update this table.
pub const LICENSING_SCHEMES: [LicensingScheme; 8] = [
    LicensingScheme {
        state: AuState::Nsw,
        licence_required: false,
        authority: "No scheme",
    },
    LicensingScheme {
        state: AuState::Vic,
        licence_required: true,
        authority: "Labour Hire Authority",
    },
    LicensingScheme {
        state: AuState::Qld,
        licence_required: true,
        authority: "Labour Hire Licensing Queensland",
    },
    LicensingScheme {
        state: AuState::Sa,
        licence_required: true,
        authority: "Consumer and Business Services",
    },
    LicensingScheme {
        state: AuState::Wa,
        licence_required: false,
        authority: "No scheme",
    },
    LicensingScheme {
        state: AuState::Tas,
        licence_required: false,
        authority: "No scheme",
    },
    LicensingScheme {
        state: AuState::Nt,
        licence_required: false,
        authority: "No scheme",
    },
    LicensingScheme {
        state: AuState::Act,
        licence_required: true,
        authority: "Access Canberra",
    },
];

pub fn scheme(state: AuState) -> &'static LicensingScheme {
    LICENSING_SCHEMES
        .iter()
        .find(|s| s.state == state)
        .expect("every state has a row")
}

/// The schemes reach on-hire contractors as well as employees, so every engagement except a
/// permanent placement needs the provider's licence in a licensing state.
pub fn licence_required(state: AuState, engagement: EngagementType) -> bool {
    scheme(state).licence_required && engagement.is_labour_hire()
}

/// Reminder thresholds before a licence expires, largest first.
pub const LICENCE_REMINDER_DAYS: [i32; 3] = [60, 30, 7];
/// Margin step reminders go this many days ahead, then again on the day.
pub const STEP_REMINDER_DAYS: i64 = 14;

/// Placement dates are Australian calendar days, so "today" is Sydney's date, not UTC's.
pub fn today() -> Date {
    laravel::now()
        .in_tz("Australia/Sydney")
        .map(|now| now.date())
        .unwrap_or_else(|_| laravel::time::today())
}

pub fn days_between(from: Date, to: Date) -> i64 {
    from.until(to).map(|span| i64::from(span.get_days())).unwrap_or(0)
}

// --- Money ----------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Margin {
    pub cents: i64,
    /// The margin as a share of the charge rate, in basis points (1% = 100), rounded half up.
    pub basis_points: i32,
}

pub fn margin(pay_cents: i64, charge_cents: i64) -> Option<Margin> {
    if charge_cents <= 0 {
        return None;
    }
    let cents = charge_cents - pay_cents;
    let scaled = i128::from(cents) * 10_000;
    let basis_points = (scaled * 2 + i128::from(charge_cents)).div_euclid(i128::from(charge_cents) * 2);
    Some(Margin {
        cents,
        basis_points: i32::try_from(basis_points).ok()?,
    })
}

/// A perm fee: salary times the fee percentage, rounded half up to the cent.
pub fn fee_cents(salary_cents: i64, fee_basis_points: i32) -> i64 {
    let scaled = i128::from(salary_cents) * i128::from(fee_basis_points);
    i64::try_from((scaled * 2 + 10_000).div_euclid(20_000)).unwrap_or(i64::MAX)
}

fn parse_fixed(raw: &str, max_fraction: usize) -> Option<i64> {
    let cleaned = raw.trim().trim_start_matches('$').replace(',', "");
    let (whole, fraction) = cleaned.split_once('.').unwrap_or((cleaned.as_str(), ""));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if (whole.is_empty() && fraction.is_empty()) || !digits(whole) || !digits(fraction) || fraction.len() > max_fraction
    {
        return None;
    }
    let whole: i64 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
    let fraction: i64 = format!("{fraction:0<max_fraction$}").parse().ok()?;
    whole
        .checked_mul(10_i64.pow(max_fraction as u32))?
        .checked_add(fraction)
}

/// "$1,234.5" becomes 123450 cents. No floating point is involved.
pub fn parse_cents(raw: &str) -> Option<i64> {
    parse_fixed(raw, 2)
}

/// "12.5" (per cent) becomes 1250 basis points.
pub fn parse_basis_points(raw: &str) -> Option<i32> {
    parse_fixed(raw.trim().trim_end_matches('%'), 2)
        .and_then(|bp| i32::try_from(bp).ok())
        .filter(|bp| *bp <= 10_000)
}

pub fn format_cents(cents: i64) -> String {
    let (sign, cents) = if cents < 0 { ("-", -cents) } else { ("", cents) };
    let dollars = (cents / 100).to_string();
    let mut grouped = String::new();
    for (index, digit) in dollars.chars().enumerate() {
        if index > 0 && (dollars.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{sign}${grouped}.{:02}", cents % 100)
}

pub fn format_basis_points(basis_points: i32) -> String {
    let whole = basis_points / 100;
    match basis_points % 100 {
        0 => format!("{whole}%"),
        part if part % 10 == 0 => format!("{whole}.{}%", part / 10),
        part => format!("{whole}.{part:02}%"),
    }
}

// --- Access ---------------------------------------------------------------------------------

pub fn can_view_placements(ctx: &OrgContext) -> bool {
    ctx.can(Permission::RequestsCreate) || ctx.can(Permission::SubmissionsViewAll)
}

/// Owners, admins and compliance export; recruiters and reviewers don't.
pub fn can_export(ctx: &OrgContext) -> bool {
    ctx.can(Permission::SubmissionsViewAll) && ctx.can(Permission::ExportData)
}

pub fn can_manage_licences(ctx: &OrgContext) -> bool {
    ctx.can(Permission::RetentionManage)
}

pub fn require_viewer(ctx: &OrgContext) -> laravel::Result<()> {
    if can_view_placements(ctx) {
        Ok(())
    } else {
        Err(Denied::PermissionDenied.into())
    }
}

pub struct Access {
    pub placement: Placement,
    pub request: JobRequest,
    pub submission: Submission,
    pub can_edit: bool,
}

pub async fn load(ctx: &OrgContext, placement_id: Uuid) -> laravel::Result<Access> {
    require_viewer(ctx)?;
    let not_found = || laravel::abort_with(404, "Placement not found.");
    let placement = Placement::find(placement_id)
        .await?
        .filter(|p| p.org_id == ctx.org_id)
        .ok_or_else(not_found)?;
    let submission = Submission::find(placement.submission_id).await?.ok_or_else(not_found)?;
    let request = JobRequest::find(submission.request_id)
        .await?
        .filter(|r| r.org_id == ctx.org_id)
        .ok_or_else(not_found)?;

    let manages = ctx.can(Permission::RequestsCreate) && can_manage_request(ctx, &request.created_by);
    if !manages && !ctx.can(Permission::SubmissionsViewAll) {
        return Err(not_found());
    }
    Ok(Access {
        placement,
        request,
        submission,
        can_edit: manages,
    })
}

async fn load_editable(ctx: &OrgContext, placement_id: Uuid) -> laravel::Result<Access> {
    let access = load(ctx, placement_id).await?;
    if !access.can_edit {
        return Err(Denied::PermissionDenied.into());
    }
    Ok(access)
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

/// Opens the compliance record when an application reaches "placed". Moving the application on
/// and back keeps the one record.
pub async fn open_for_submission(ctx: &OrgContext, org_id: Uuid, submission_id: Uuid) -> laravel::Result<()> {
    let created: Option<Uuid> = db::query!(
        "INSERT INTO placements (org_id, submission_id) VALUES ({org_id}, {submission_id})
         ON CONFLICT (submission_id) DO NOTHING RETURNING id"
    )
    .scalar()
    .await?;
    if let Some(id) = created {
        audit_org(ctx, "placement.created", "placement", id).await?;
    }
    Ok(())
}

// --- Editing --------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlacementInput {
    pub engagement_type: Option<EngagementType>,
    pub start_date: Option<Date>,
    pub end_date: Option<Date>,
    pub work_state: Option<AuState>,
    pub labour_hire_licence: Option<String>,
    pub sjsp_applies: Option<SjspStatus>,
    pub sjsp_order_ref: Option<String>,
    pub rate_unit: Option<RateUnit>,
    pub pay_rate_cents: Option<i64>,
    pub charge_rate_cents: Option<i64>,
    pub salary_cents: Option<i64>,
    pub fee_basis_points: Option<i32>,
}

impl From<&Placement> for PlacementInput {
    fn from(p: &Placement) -> Self {
        Self {
            engagement_type: p.engagement_type,
            start_date: p.start_date,
            end_date: p.end_date,
            work_state: p.work_state,
            labour_hire_licence: p.labour_hire_licence.clone(),
            sjsp_applies: Some(p.sjsp_applies),
            sjsp_order_ref: p.sjsp_order_ref.clone(),
            rate_unit: p.rate_unit,
            pay_rate_cents: p.pay_rate_cents,
            charge_rate_cents: p.charge_rate_cents,
            salary_cents: p.salary_cents,
            fee_basis_points: p.fee_basis_points,
        }
    }
}

fn bad(message: &str) -> laravel::Error {
    laravel::abort_with(400, message)
}

fn trimmed(value: Option<String>, max: usize, what: &str) -> laravel::Result<Option<String>> {
    let value = value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    if value.as_ref().is_some_and(|v| v.chars().count() > max) {
        return Err(bad(&format!("{what} is too long.")));
    }
    Ok(value)
}

/// Checks a record and clears the money fields that don't apply to its engagement type. A blank
/// licence in a licensing state takes the organisation's register entry.
pub async fn validate(org_id: Uuid, input: PlacementInput) -> laravel::Result<PlacementInput> {
    let engagement = input.engagement_type.ok_or_else(|| bad("Choose an engagement type."))?;
    let state = input.work_state.ok_or_else(|| bad("Choose the work location state."))?;
    let start = input.start_date.ok_or_else(|| bad("Enter the start date."))?;
    if !engagement.is_permanent() && input.end_date.is_none() {
        return Err(bad("Enter the end date for a contract placement."));
    }
    if input.end_date.is_some_and(|end| end < start) {
        return Err(bad("The end date must be on or after the start date."));
    }

    let mut licence = trimmed(input.labour_hire_licence, 64, "The licence number")?;
    if licence_required(state, engagement) {
        if licence.is_none() {
            licence = register_entry(org_id, state).await?.map(|l| l.licence_number);
        }
        if licence.is_none() {
            return Err(bad(&format!(
                "{} requires a labour hire licence. Add the licence number, or add it to the licence register.",
                state.code()
            )));
        }
    }
    let sjsp_order_ref = trimmed(input.sjsp_order_ref, 120, "The order reference")?;

    let output = PlacementInput {
        engagement_type: Some(engagement),
        start_date: Some(start),
        end_date: input.end_date,
        work_state: Some(state),
        labour_hire_licence: licence,
        sjsp_applies: Some(input.sjsp_applies.unwrap_or(SjspStatus::Unknown)),
        sjsp_order_ref,
        ..PlacementInput::default()
    };

    if engagement.is_permanent() {
        let salary = input
            .salary_cents
            .filter(|s| *s > 0)
            .ok_or_else(|| bad("Enter the salary."))?;
        let fee = input
            .fee_basis_points
            .filter(|f| (0..=10_000).contains(f))
            .ok_or_else(|| bad("Enter a fee between 0% and 100%."))?;
        return Ok(PlacementInput {
            salary_cents: Some(salary),
            fee_basis_points: Some(fee),
            ..output
        });
    }

    let unit = input
        .rate_unit
        .ok_or_else(|| bad("Choose whether rates are per hour or per day."))?;
    let pay = input
        .pay_rate_cents
        .filter(|p| *p > 0)
        .ok_or_else(|| bad("Enter the pay rate."))?;
    let charge = input
        .charge_rate_cents
        .filter(|c| *c > 0)
        .ok_or_else(|| bad("Enter the charge rate."))?;
    if charge < pay {
        return Err(bad("The charge rate must be at least the pay rate."));
    }
    Ok(PlacementInput {
        rate_unit: Some(unit),
        pay_rate_cents: Some(pay),
        charge_rate_cents: Some(charge),
        ..output
    })
}

fn contractor_terms(p: &Placement) -> (Option<RateUnit>, Option<i64>, Option<i64>) {
    (p.rate_unit, p.pay_rate_cents, p.charge_rate_cents)
}

pub async fn update(ctx: &OrgContext, placement_id: Uuid, input: PlacementInput) -> laravel::Result<Placement> {
    let Access { mut placement, .. } = load_editable(ctx, placement_id).await?;
    let input = validate(ctx.org_id, input).await?;
    let before = contractor_terms(&placement);

    update!(placement {
        engagement_type: input.engagement_type,
        start_date: input.start_date,
        end_date: input.end_date,
        work_state: input.work_state,
        labour_hire_licence: input.labour_hire_licence,
        sjsp_applies: input.sjsp_applies.unwrap_or(SjspStatus::Unknown),
        sjsp_order_ref: input.sjsp_order_ref,
        rate_unit: input.rate_unit,
        pay_rate_cents: input.pay_rate_cents,
        charge_rate_cents: input.charge_rate_cents,
        salary_cents: input.salary_cents,
        fee_basis_points: input.fee_basis_points,
    })
    .await?;
    audit_org(ctx, "placement.updated", "placement", placement.id).await?;

    if contractor_terms(&placement) != before {
        notify_contractor(&placement, ContractorNotice::Updated).await?;
    }
    Ok(placement)
}

// --- Margin schedule ------------------------------------------------------------------------

pub async fn add_step(
    ctx: &OrgContext,
    placement_id: Uuid,
    effective_on: Date,
    margin_basis_points: i32,
) -> laravel::Result<PlacementMarginStep> {
    let Access { placement, .. } = load_editable(ctx, placement_id).await?;
    if placement.engagement_type.is_none_or(EngagementType::is_permanent) {
        return Err(bad(
            "Margin steps apply to contract placements. Save the contract details first.",
        ));
    }
    if effective_on <= today() {
        return Err(bad("A margin step must start after today."));
    }
    if placement.end_date.is_some_and(|end| effective_on > end) {
        return Err(bad("A margin step must start before the placement ends."));
    }
    if !(0..=10_000).contains(&margin_basis_points) {
        return Err(bad("Enter a margin between 0% and 100%."));
    }

    let step = laravel::model::create!(PlacementMarginStep {
        placement_id: placement.id,
        effective_on,
        margin_basis_points,
    })
    .await?;
    audit_org(ctx, "placement.margin_step.created", "placement_margin_step", step.id).await?;
    notify_contractor(&placement, ContractorNotice::Updated).await?;
    Ok(step)
}

async fn editable_step(ctx: &OrgContext, step_id: Uuid) -> laravel::Result<(PlacementMarginStep, Placement)> {
    let step = PlacementMarginStep::find(step_id)
        .await?
        .ok_or_else(|| laravel::abort_with(404, "Margin step not found."))?;
    let Access { placement, .. } = load_editable(ctx, step.placement_id).await?;
    Ok((step, placement))
}

/// The recruiter confirms the new margin is in place, scheduled or already overdue.
pub async fn confirm_step(ctx: &OrgContext, step_id: Uuid) -> laravel::Result<()> {
    let (mut step, placement) = editable_step(ctx, step_id).await?;
    if step.status == MarginStepStatus::Applied {
        return Err(laravel::abort_with(409, "This margin step is already applied."));
    }
    update!(step {
        status: MarginStepStatus::Applied,
        applied_at: Some(Timestamp::from(laravel::now())),
        applied_by: Some(ctx.user_id.clone()),
    })
    .await?;
    audit_org(ctx, "placement.margin_step.applied", "placement_margin_step", step.id).await?;
    notify_contractor(&placement, ContractorNotice::Updated).await
}

pub async fn remove_step(ctx: &OrgContext, step_id: Uuid) -> laravel::Result<()> {
    let (step, placement) = editable_step(ctx, step_id).await?;
    if step.status == MarginStepStatus::Applied {
        return Err(laravel::abort_with(409, "An applied margin step stays on the record."));
    }
    let id = step.id;
    db::query!("DELETE FROM placement_margin_steps WHERE id = {id}")
        .delete()
        .await?;
    audit_org(ctx, "placement.margin_step.deleted", "placement_margin_step", id).await?;
    notify_contractor(&placement, ContractorNotice::Updated).await
}

pub async fn steps_for(placement_id: Uuid) -> laravel::Result<Vec<PlacementMarginStep>> {
    PlacementMarginStep::query()
        .filter(PlacementMarginStep::placement_id.eq(placement_id))
        .order_by(PlacementMarginStep::effective_on.asc())
        .get()
        .await
}

/// Scheduled steps whose effective date has passed without confirmation become overdue. Returns
/// each step with its organisation.
pub async fn mark_overdue_steps() -> laravel::Result<Vec<(Uuid, Uuid)>> {
    let today = today();
    db::query!(
        "UPDATE placement_margin_steps st SET status = 'overdue', updated_at = now()
         FROM placements p WHERE p.id = st.placement_id AND st.status = 'scheduled' AND st.effective_on < {today}
         RETURNING st.id, p.org_id"
    )
    .select()
    .await?
    .iter()
    .map(|r| Ok((r.try_get("id")?, r.try_get("org_id")?)))
    .collect()
}

// --- Contractor transparency ----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractorNotice {
    Shared,
    Updated,
}

async fn notify_contractor(placement: &Placement, notice: ContractorNotice) -> laravel::Result<()> {
    if placement.shared_with_candidate_at.is_none() {
        return Ok(());
    }
    crate::jobs::NotifyContractorRates {
        placement_id: placement.id,
        notice,
    }
    .dispatch()
    .await?;
    Ok(())
}

pub async fn share_with_candidate(ctx: &OrgContext, placement_id: Uuid) -> laravel::Result<()> {
    let Access {
        mut placement,
        submission,
        ..
    } = load_editable(ctx, placement_id).await?;
    if submission.candidate_account_id.is_none() {
        return Err(laravel::abort_with(
            409,
            "This candidate applied without a Recruvault account, so there is nowhere to show the summary.",
        ));
    }
    if placement.engagement_type.is_none_or(EngagementType::is_permanent) || placement.pay_rate_cents.is_none() {
        return Err(bad("Save the contract rates before sharing the rate summary."));
    }
    if placement.shared_with_candidate_at.is_some() {
        return Err(laravel::abort_with(409, "The rate summary is already shared."));
    }
    update!(placement {
        shared_with_candidate_at: Some(Timestamp::from(laravel::now())),
    })
    .await?;
    audit_org(ctx, "placement.shared_with_candidate", "placement", placement.id).await?;
    notify_contractor(&placement, ContractorNotice::Shared).await
}

/// What a contractor sees about their own placement once it's shared: pay, margin, end date and
/// upcoming margin steps. Nothing before the share.
pub async fn contractor_summaries(candidate_account_id: Uuid) -> laravel::Result<HashMap<Uuid, Value>> {
    let placements: Vec<Placement> = Placement::query()
        .filter(
            Placement::shared_with_candidate_at.is_not_null()
                & Placement::submission_id.is_in(
                    db::table("submissions")
                        .select(["id"])
                        .filter(db::col("candidate_account_id").eq(candidate_account_id)),
                ),
        )
        .get()
        .await?;

    let mut summaries = HashMap::new();
    for placement in placements {
        let steps = steps_for(placement.id)
            .await?
            .into_iter()
            .filter(|s| s.status != MarginStepStatus::Applied)
            .map(|s| json!({ "effectiveOn": s.effective_on, "marginBasisPoints": s.margin_basis_points }))
            .collect::<Vec<_>>();
        let margin = placement
            .pay_rate_cents
            .zip(placement.charge_rate_cents)
            .and_then(|(pay, charge)| margin(pay, charge));
        summaries.insert(
            placement.submission_id,
            json!({
                "engagementType": placement.engagement_type, "rateUnit": placement.rate_unit,
                "payRateCents": placement.pay_rate_cents, "margin": margin,
                "startDate": placement.start_date, "endDate": placement.end_date,
                "upcomingSteps": steps, "sharedAt": placement.shared_with_candidate_at,
            }),
        );
    }
    Ok(summaries)
}

// --- Licence register -----------------------------------------------------------------------

pub async fn register_entry(org_id: Uuid, state: AuState) -> laravel::Result<Option<LabourHireLicence>> {
    LabourHireLicence::query()
        .filter(LabourHireLicence::org_id.eq(org_id) & LabourHireLicence::state.eq(state))
        .first()
        .await
}

pub async fn register(org_id: Uuid) -> laravel::Result<Vec<LabourHireLicence>> {
    LabourHireLicence::query()
        .filter(LabourHireLicence::org_id.eq(org_id))
        .order_by(LabourHireLicence::state.asc())
        .get()
        .await
}

pub async fn save_licence(
    ctx: &OrgContext,
    state: AuState,
    licence_number: &str,
    expires_on: Date,
) -> laravel::Result<()> {
    if !can_manage_licences(ctx) {
        return Err(Denied::PermissionDenied.into());
    }
    let number = licence_number.trim();
    if number.is_empty() || number.chars().count() > 64 {
        return Err(bad("Enter the licence number."));
    }
    let org_id = ctx.org_id;
    // A new expiry date starts its reminders again...
    let id: Uuid = db::query!(
        "INSERT INTO labour_hire_licences (org_id, state, licence_number, expires_on) VALUES ({org_id}, {state}, {number}, {expires_on})
         ON CONFLICT (org_id, state) DO UPDATE SET licence_number = EXCLUDED.licence_number, expires_on = EXCLUDED.expires_on,
           reminded_days = CASE WHEN labour_hire_licences.expires_on = EXCLUDED.expires_on THEN labour_hire_licences.reminded_days END,
           updated_at = now()
         RETURNING id"
    )
    .scalar()
    .await?
    .ok_or_else(|| laravel::Error::msg("Licence was not saved."))?;
    audit_org(ctx, "labour_hire_licence.saved", "labour_hire_licence", id).await
}

pub async fn remove_licence(ctx: &OrgContext, licence_id: Uuid) -> laravel::Result<()> {
    if !can_manage_licences(ctx) {
        return Err(Denied::PermissionDenied.into());
    }
    let org_id = ctx.org_id;
    let deleted = db::query!("DELETE FROM labour_hire_licences WHERE id = {licence_id} AND org_id = {org_id}")
        .delete()
        .await?;
    if deleted == 0 {
        return Err(laravel::abort_with(404, "Licence not found."));
    }
    audit_org(ctx, "labour_hire_licence.deleted", "labour_hire_licence", licence_id).await
}

/// The reminder threshold due for a licence, if not yet sent: the smallest threshold already
/// reached, so a licence entered a week before expiry gets one reminder, not three.
pub fn due_reminder(days_left: i64, already_sent: Option<i32>) -> Option<i32> {
    if days_left < 0 {
        return None;
    }
    LICENCE_REMINDER_DAYS
        .iter()
        .copied()
        .filter(|threshold| days_left <= i64::from(*threshold))
        .min()
        .filter(|threshold| already_sent.is_none_or(|sent| *threshold < sent))
}

// --- Listings, warnings and export ----------------------------------------------------------

pub struct Listed {
    pub placement: Placement,
    pub request_id: Uuid,
    pub role_title: String,
    pub candidate: Option<String>,
}

/// Every placement the caller may see, newest first.
pub async fn visible(ctx: &OrgContext) -> laravel::Result<Vec<Listed>> {
    let (org, me, all) = (ctx.org_id, &ctx.user_id, ctx.can(Permission::SubmissionsViewAll));
    let mine = ctx.can(Permission::RequestsCreate);
    let rows = db::query!(
        "SELECT p.id, r.id AS request_id, r.title, coalesce(u.name, s.responder_email) AS candidate
         FROM placements p JOIN submissions s ON s.id = p.submission_id JOIN requests r ON r.id = s.request_id
         LEFT JOIN candidate_accounts c ON c.id = s.candidate_account_id LEFT JOIN \"user\" u ON u.id = c.user_id
         WHERE p.org_id = {org} AND r.org_id = {org} AND ({all} OR ({mine} AND r.created_by = {me}))"
    )
    .select()
    .await?;
    let mut details: HashMap<Uuid, (Uuid, String, Option<String>)> = HashMap::new();
    for row in &rows {
        details.insert(
            row.try_get("id")?,
            (
                row.try_get("request_id")?,
                row.try_get("title")?,
                row.try_get("candidate")?,
            ),
        );
    }
    let ids: Vec<Uuid> = details.keys().copied().collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let placements = Placement::query()
        .filter(Placement::org_id.eq(org) & Placement::id.is_in(ids))
        .order_by(Placement::created_at.desc())
        .get()
        .await?;
    Ok(placements
        .into_iter()
        .filter_map(|placement| {
            let (request_id, role_title, candidate) = details.remove(&placement.id)?;
            Some(Listed {
                placement,
                request_id,
                role_title,
                candidate,
            })
        })
        .collect())
}

/// Recorded and not yet ended. A placement starting later counts, so its licence is checked now.
pub fn is_active(placement: &Placement, today: Date) -> bool {
    placement.engagement_type.is_some() && placement.end_date.is_none_or(|end| end >= today)
}

pub fn summary_json(placement: &Placement) -> Value {
    let margin = placement
        .pay_rate_cents
        .zip(placement.charge_rate_cents)
        .and_then(|(pay, charge)| margin(pay, charge));
    let fee = placement
        .salary_cents
        .zip(placement.fee_basis_points)
        .map(|(salary, fee)| fee_cents(salary, fee));
    json!({
        "id": placement.id, "submissionId": placement.submission_id,
        "engagementType": placement.engagement_type, "startDate": placement.start_date, "endDate": placement.end_date,
        "workState": placement.work_state, "labourHireLicence": placement.labour_hire_licence,
        "sjspApplies": placement.sjsp_applies, "sjspOrderRef": placement.sjsp_order_ref,
        "rateUnit": placement.rate_unit, "payRateCents": placement.pay_rate_cents,
        "chargeRateCents": placement.charge_rate_cents, "margin": margin,
        "salaryCents": placement.salary_cents, "feeBasisPoints": placement.fee_basis_points, "feeCents": fee,
        "sharedWithCandidateAt": placement.shared_with_candidate_at,
        "createdAt": placement.created_at, "updatedAt": placement.updated_at,
    })
}

/// Overdue margin steps and licence gaps on active placements, for the dashboard.
pub async fn alerts(ctx: &OrgContext) -> laravel::Result<Value> {
    if !can_view_placements(ctx) {
        return Ok(json!({ "overdueSteps": [], "licenceWarnings": [] }));
    }
    let today = today();
    let listed = visible(ctx).await?;
    let register: HashMap<AuState, LabourHireLicence> =
        register(ctx.org_id).await?.into_iter().map(|l| (l.state, l)).collect();

    let mut licence_warnings = Vec::new();
    for item in listed.iter().filter(|l| is_active(&l.placement, today)) {
        let (Some(state), Some(engagement)) = (item.placement.work_state, item.placement.engagement_type) else {
            continue;
        };
        if !licence_required(state, engagement) {
            continue;
        }
        let problem = match register.get(&state) {
            None => "missing",
            Some(licence) if licence.expires_on < today => "expired",
            Some(_) => continue,
        };
        licence_warnings.push(json!({
            "placementId": item.placement.id, "roleTitle": item.role_title, "candidate": item.candidate,
            "state": state, "problem": problem,
        }));
    }

    let ids: Vec<Uuid> = listed.iter().map(|l| l.placement.id).collect();
    let overdue = if ids.is_empty() {
        Vec::new()
    } else {
        PlacementMarginStep::query()
            .filter(
                PlacementMarginStep::placement_id.is_in(ids)
                    & PlacementMarginStep::status.eq(MarginStepStatus::Overdue),
            )
            .order_by(PlacementMarginStep::effective_on.asc())
            .get()
            .await?
    };
    let overdue_steps: Vec<Value> = overdue
        .iter()
        .filter_map(|step| {
            let item = listed.iter().find(|l| l.placement.id == step.placement_id)?;
            Some(json!({
                "stepId": step.id, "placementId": step.placement_id, "roleTitle": item.role_title,
                "candidate": item.candidate, "effectiveOn": step.effective_on,
                "marginBasisPoints": step.margin_basis_points,
            }))
        })
        .collect();

    Ok(json!({ "overdueSteps": overdue_steps, "licenceWarnings": licence_warnings }))
}

fn engagement_label(engagement: Option<EngagementType>) -> &'static str {
    engagement.map(EngagementType::label).unwrap_or_default()
}

fn optional<T: ToString>(value: Option<T>) -> String {
    value.map(|v| v.to_string()).unwrap_or_default()
}

/// The CSV columns of the compliance export, one row per active placement.
pub async fn export_rows(ctx: &OrgContext) -> laravel::Result<Vec<Vec<String>>> {
    let today = today();
    let register: HashMap<AuState, LabourHireLicence> =
        register(ctx.org_id).await?.into_iter().map(|l| (l.state, l)).collect();
    let mut rows = vec![
        [
            "placement_id",
            "role",
            "candidate",
            "engagement_type",
            "work_state",
            "licence_required",
            "labour_hire_licence",
            "register_licence_expires_on",
            "sjsp_applies",
            "sjsp_order_ref",
            "start_date",
            "end_date",
            "rate_unit",
            "pay_rate",
            "charge_rate",
            "margin",
            "margin_percent",
            "salary",
            "fee_percent",
        ]
        .map(str::to_owned)
        .to_vec(),
    ];

    for item in visible(ctx).await?.iter().filter(|l| is_active(&l.placement, today)) {
        let p = &item.placement;
        let required = p
            .work_state
            .zip(p.engagement_type)
            .is_some_and(|(state, engagement)| licence_required(state, engagement));
        let margin = p
            .pay_rate_cents
            .zip(p.charge_rate_cents)
            .and_then(|(pay, charge)| margin(pay, charge));
        rows.push(vec![
            p.id.to_string(),
            item.role_title.clone(),
            item.candidate.clone().unwrap_or_default(),
            engagement_label(p.engagement_type).to_owned(),
            p.work_state.map(|s| s.code().to_owned()).unwrap_or_default(),
            if required { "yes" } else { "no" }.to_owned(),
            p.labour_hire_licence.clone().unwrap_or_default(),
            optional(p.work_state.and_then(|s| register.get(&s)).map(|l| l.expires_on)),
            serde_json::to_value(p.sjsp_applies)?
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            p.sjsp_order_ref.clone().unwrap_or_default(),
            optional(p.start_date),
            optional(p.end_date),
            optional(p.rate_unit.map(|u| if u == RateUnit::Hour { "hour" } else { "day" })),
            optional(p.pay_rate_cents.map(format_cents)),
            optional(p.charge_rate_cents.map(format_cents)),
            optional(margin.map(|m| format_cents(m.cents))),
            optional(margin.map(|m| format_basis_points(m.basis_points))),
            optional(p.salary_cents.map(format_cents)),
            optional(p.fee_basis_points.map(format_basis_points)),
        ]);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_parses_without_floating_point() {
        assert_eq!(parse_cents("85"), Some(8_500));
        assert_eq!(parse_cents("$1,234.5"), Some(123_450));
        assert_eq!(parse_cents("0.07"), Some(7));
        assert_eq!(parse_cents("1.234"), None);
        assert_eq!(parse_cents("-5"), None);
        assert_eq!(parse_cents(""), None);
        assert_eq!(parse_basis_points("12.5"), Some(1_250));
        assert_eq!(parse_basis_points("12.5%"), Some(1_250));
        assert_eq!(parse_basis_points("101"), None);
        assert_eq!(format_cents(123_450), "$1,234.50");
        assert_eq!(format_cents(5), "$0.05");
        assert_eq!(format_basis_points(1_250), "12.5%");
        assert_eq!(format_basis_points(1_234), "12.34%");
        assert_eq!(format_basis_points(1_500), "15%");
    }
}
