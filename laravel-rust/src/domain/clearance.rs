//! The AGSVA clearance lifecycle: a seeker's self-declared clearance record and its lapse
//! guidance, revalidation reminders, a role's clearance requirement and whether the employer can
//! sponsor it, and a recruiter's optional Security Officer attestation on a submission.
//!
//! Nothing here verifies a clearance. There is no public verification service, so every value is
//! labelled self-declared and an attestation only records what a recruiter says they confirmed.

use laravel::db;
use laravel::str::Uuid;
use laravel::time::civil::{Date, Weekday};
use laravel::time::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::access::guards::{CandidateContext, OrgContext, UnlockedVault};
use crate::access::rbac;
use crate::audit::{self, Entry};
use crate::crypto::keys::{self, KeyMaterial, WrapSpec};
use crate::domain::review::{assert_submission_access, can_manage_request};
use crate::domain::wallet;
use crate::http::RequestMeta;
use crate::mail::{self, Email};
use crate::models::{ActorType, ClearanceRecord, ClearanceSponsorType, ClearanceStatus, JobRequest, WalletItem};

/// AGSVA clearance levels, lowest to highest. TS-PA replaced PV from 20 November 2025; PV holders
/// move across at revalidation.
pub const LEVELS: [&str; 5] = ["baseline", "nv1", "nv2", "pv", "tspa"];

// Revalidation cycles in years, per AGSVA's published revalidation periods (Dec 2026). NV2 and
// PV are sometimes quoted as 5 to 7 years; AGSVA's current cycle is 7.
pub const BASELINE_REVALIDATION_YEARS: i64 = 15;
pub const NV1_REVALIDATION_YEARS: i64 = 10;
pub const NV2_REVALIDATION_YEARS: i64 = 7;
pub const PV_REVALIDATION_YEARS: i64 = 7;
pub const TSPA_REVALIDATION_YEARS: i64 = 7;

/// Months before the next revalidation date that an inactive clearance's holder is reminded.
pub const REMINDER_MONTHS: [i32; 4] = [12, 6, 3, 1];

/// Who may sponsor a clearance for a role.
pub const SPONSORS: [&str; 5] = ["none", "disp_1", "disp_2", "disp_3", "commonwealth"];

const DETAILS_PURPOSE: &str = "clearance_record";
const SNAPSHOT_PURPOSE: &str = "submission_clearance";
const ATTESTATION_PURPOSE: &str = "clearance_attestation";

fn refuse(message: &str) -> laravel::Error {
    laravel::abort_with(422, message)
}

pub fn today() -> Date {
    laravel::now().date()
}

/// Accepts stored codes and the labels people type: "NV1", "TS-PA", "Baseline".
pub fn normalise_level(raw: &str) -> Option<&'static str> {
    let code: String = raw
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    LEVELS.iter().copied().find(|level| *level == code)
}

pub fn level_label(level: &str) -> &'static str {
    match level {
        "baseline" => "Baseline",
        "nv1" => "NV1",
        "nv2" => "NV2",
        "pv" => "PV",
        "tspa" => "TS-PA",
        _ => "Unknown",
    }
}

fn rank(level: &str) -> Option<usize> {
    LEVELS.iter().position(|l| *l == level)
}

pub fn revalidation_years(level: &str) -> Option<i64> {
    match level {
        "baseline" => Some(BASELINE_REVALIDATION_YEARS),
        "nv1" => Some(NV1_REVALIDATION_YEARS),
        "nv2" => Some(NV2_REVALIDATION_YEARS),
        "pv" => Some(PV_REVALIDATION_YEARS),
        "tspa" => Some(TSPA_REVALIDATION_YEARS),
        _ => None,
    }
}

/// AGSVA vetting fees from 1 July 2026, in cents excluding GST. PV and TS-PA aren't published.
pub fn vetting_fee_cents(level: &str) -> Option<i64> {
    match level {
        "baseline" => Some(81_091),
        "nv1" => Some(172_455),
        "nv2" => Some(344_545),
        _ => None,
    }
}

/// AGSVA's rolling median processing times in business days.
pub fn median_business_days(level: &str) -> Option<i64> {
    match level {
        "baseline" => Some(21),
        "nv1" => Some(70),
        "nv2" => Some(104),
        _ => None,
    }
}

/// The next revalidation date: one cycle after the last revalidation, or after the grant.
pub fn next_revalidation(level: &str, granted_on: Option<Date>, last_revalidated_on: Option<Date>) -> Option<Date> {
    let from = last_revalidated_on.or(granted_on)?;
    from.checked_add(revalidation_years(level)?.years()).ok()
}

/// Weekends are skipped; public holidays aren't, so treat the result as approximate.
pub fn add_business_days(from: Date, days: i64) -> Date {
    let mut date = from;
    let mut left = days;
    while left > 0 {
        date = date.tomorrow().unwrap_or(date);
        if !matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday) {
            left -= 1;
        }
    }
    date
}

/// The reminder due now: the nearest threshold already reached, so a late first run sends one
/// email rather than every missed one.
pub fn due_reminder(next_revalidation_on: Date, today: Date) -> Option<i32> {
    if today >= next_revalidation_on {
        return None;
    }
    REMINDER_MONTHS.iter().rev().copied().find(|months| {
        next_revalidation_on
            .checked_sub(months.months())
            .is_ok_and(|start| today >= start)
    })
}

/// The highest level a DISP membership level may sponsor.
pub fn disp_cap(sponsor: &str) -> Option<&'static str> {
    match sponsor {
        "disp_1" => Some("baseline"),
        "disp_2" => Some("nv1"),
        "disp_3" => Some("nv2"),
        _ => None,
    }
}

/// Commonwealth agencies sponsor any level. DISP members sponsor up to their membership cap and
/// never PV or TS-PA.
pub fn can_sponsor(required: &str, sponsor: &str) -> bool {
    match sponsor {
        "commonwealth" => rank(required).is_some(),
        _ => match (disp_cap(sponsor).and_then(rank), rank(required)) {
            (Some(cap), Some(level)) => level <= cap,
            _ => false,
        },
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sponsorability {
    pub required: &'static str,
    pub sponsor: String,
    pub sponsorable: bool,
    pub summary: String,
    pub security_officer_note: Option<String>,
    pub fee_cents: Option<i64>,
    pub median_business_days: Option<i64>,
    pub estimated_clear_by: Option<Date>,
}

/// Whether the employer can sponsor the role's clearance for a candidate who doesn't hold it,
/// and roughly how long a new clearance takes from today.
pub fn sponsorability(required: &str, sponsor: &str, today: Date) -> Option<Sponsorability> {
    let required = normalise_level(required)?;
    let label = level_label(required);
    let sponsorable = can_sponsor(required, sponsor);
    let summary = match sponsor {
        _ if sponsorable && sponsor == "commonwealth" => {
            format!("Sponsorable: a Commonwealth agency can sponsor {label}.")
        }
        _ if sponsorable => format!(
            "Sponsorable: DISP Level {} can sponsor up to {}.",
            &sponsor[5..],
            level_label(disp_cap(sponsor).unwrap_or_default())
        ),
        _ if matches!(required, "pv" | "tspa") && sponsor.starts_with("disp_") => {
            format!(
                "Not sponsorable: DISP members can't sponsor {label}. Only already-cleared candidates can be placed."
            )
        }
        _ if sponsor.starts_with("disp_") => format!(
            "Not sponsorable: DISP Level {} can sponsor up to {}, below {label}. Only already-cleared candidates can be placed.",
            &sponsor[5..],
            level_label(disp_cap(sponsor).unwrap_or_default())
        ),
        _ => format!(
            "Not sponsorable: the employer can't sponsor. Only candidates already holding {label} can be placed."
        ),
    };
    let security_officer_note = (sponsorable && sponsor.starts_with("disp_")).then(|| {
        let minimum = if rank(required) > rank("nv1") { label } else { "NV1" };
        format!("The DISP member's Security Officer must hold at least {minimum}.")
    });
    let median = median_business_days(required).filter(|_| sponsorable);

    Some(Sponsorability {
        required,
        sponsor: sponsor.to_owned(),
        sponsorable,
        summary,
        security_officer_note,
        fee_cents: vetting_fee_cents(required).filter(|_| sponsorable),
        median_business_days: median,
        estimated_clear_by: median.map(|days| add_business_days(today, days)),
    })
}

/// A candidate's declared clearance against a role's requirement.
pub fn assess(required: &str, level: Option<&str>, status: Option<ClearanceStatus>) -> &'static str {
    let Some(level) = level.and_then(normalise_level) else {
        return "not_declared";
    };
    match status {
        Some(ClearanceStatus::Expired) => "expired",
        _ if rank(level) < rank(required) => "below",
        Some(ClearanceStatus::Inactive) => "inactive",
        _ => "meets",
    }
}

// --- The candidate's record -------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Details {
    sponsor_name: Option<String>,
    granted_on: Option<Date>,
    last_revalidated_on: Option<Date>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordInput {
    pub level: String,
    pub status: ClearanceStatus,
    pub sponsor_type: ClearanceSponsorType,
    pub sponsor_name: Option<String>,
    pub granted_on: Option<Date>,
    pub last_revalidated_on: Option<Date>,
    /// Computed from the cycle when left out.
    pub next_revalidation_on: Option<Date>,
    pub csid: Option<String>,
    #[serde(default)]
    pub changing_employer: bool,
    #[serde(default = "enabled")]
    pub reminders_enabled: bool,
}

fn enabled() -> bool {
    true
}

fn trimmed(value: Option<String>, max: usize) -> laravel::Result<Option<String>> {
    match value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()) {
        Some(v) if v.chars().count() > max => Err(refuse("A clearance detail is too long.")),
        other => Ok(other),
    }
}

async fn audit_candidate(ctx: &CandidateContext, action: &str) -> laravel::Result<()> {
    let actor = ctx.candidate_account_id.to_string();
    audit::record(
        Entry::new(
            ActorType::Candidate,
            Some(&actor),
            action,
            "clearance_record",
            Some(&actor),
        )
        .meta(&RequestMeta::current()),
    )
    .await
}

/// Saves the record. The level and CSID go to the existing encrypted wallet items, so wallet
/// pre-fill keeps working; sponsor name and dates are encrypted under the seeker's key. Status
/// and the next revalidation date stay readable so reminders run without the seeker's key.
pub async fn save(ctx: &CandidateContext, vault: &UnlockedVault, input: RecordInput) -> laravel::Result<()> {
    let level = normalise_level(&input.level).ok_or_else(|| refuse("Choose a supported clearance level."))?;
    let today = today();
    if input.granted_on.is_some_and(|d| d > today) || input.last_revalidated_on.is_some_and(|d| d > today) {
        return Err(refuse("Grant and revalidation dates can't be in the future."));
    }
    if let (Some(granted), Some(last)) = (input.granted_on, input.last_revalidated_on)
        && last < granted
    {
        return Err(refuse("The last revalidation can't be before the grant date."));
    }
    let details = Details {
        sponsor_name: trimmed(input.sponsor_name, 160)?,
        granted_on: input.granted_on,
        last_revalidated_on: input.last_revalidated_on,
    };
    let csid = trimmed(input.csid, 64)?;
    let next = input
        .next_revalidation_on
        .or_else(|| next_revalidation(level, details.granted_on, details.last_revalidated_on));

    let owner = ctx.candidate_account_id;
    let (encrypted, dek_id) = keys::encrypt_field(
        &serde_json::to_string(&details)?,
        &WrapSpec::Crk {
            crk: vault.crk.clone(),
            owner_type: "candidate".into(),
            owner_id: owner,
            purpose: DETAILS_PURPOSE.into(),
            key_version: vault.vault_version,
        },
    )
    .await?;
    let existing = ClearanceRecord::find(owner).await?;
    let (status, sponsor_type, at) = (input.status, input.sponsor_type, Timestamp::from(laravel::now()));
    let (changing, reminders) = (input.changing_employer, input.reminders_enabled);
    db::query!(
        "INSERT INTO clearance_records (candidate_account_id, status, sponsor_type, details_encrypted, dek_id, next_revalidation_on, changing_employer, reminders_enabled, updated_at)
         VALUES ({owner}, {status}, {sponsor_type}, {encrypted}, {dek_id}, {next}, {changing}, {reminders}, {at})
         ON CONFLICT (candidate_account_id) DO UPDATE SET status = EXCLUDED.status, sponsor_type = EXCLUDED.sponsor_type,
           details_encrypted = EXCLUDED.details_encrypted, dek_id = EXCLUDED.dek_id, next_revalidation_on = EXCLUDED.next_revalidation_on,
           changing_employer = EXCLUDED.changing_employer, reminders_enabled = EXCLUDED.reminders_enabled, updated_at = EXCLUDED.updated_at"
    )
    .insert()
    .await?;
    if let Some(old) = existing.as_ref().and_then(|r| r.dek_id) {
        keys::shred_data_key(old).await?;
    }

    wallet::upsert_item(ctx, vault, "clearance_level", level).await?;
    match csid {
        Some(csid) => wallet::upsert_item(ctx, vault, "clearance_id", &csid).await?,
        None => {
            if let Some(item) = wallet_item(owner, "clearance_id").await? {
                wallet::delete_item(ctx, item.id).await?;
            }
        }
    }

    audit_candidate(
        ctx,
        if existing.is_some() {
            "clearance.updated"
        } else {
            "clearance.created"
        },
    )
    .await
}

/// Removes the lifecycle record. The level and CSID credentials stay until deleted separately.
pub async fn remove(ctx: &CandidateContext) -> laravel::Result<()> {
    let owner = ctx.candidate_account_id;
    let Some(record) = ClearanceRecord::find(owner).await? else {
        return Err(laravel::abort_with(404, "Not found."));
    };
    if let Some(dek_id) = record.dek_id {
        keys::shred_data_key(dek_id).await?;
    }
    db::query!("DELETE FROM clearance_records WHERE candidate_account_id = {owner}")
        .delete()
        .await?;
    db::query!("DELETE FROM clearance_reminders WHERE candidate_account_id = {owner}")
        .delete()
        .await?;
    audit_candidate(ctx, "clearance.deleted").await
}

async fn wallet_item(owner: Uuid, kind: &str) -> laravel::Result<Option<WalletItem>> {
    WalletItem::query()
        .filter(WalletItem::candidate_account_id.eq(owner) & WalletItem::kind.eq(kind))
        .first()
        .await
}

async fn decrypt_item(owner: Uuid, kind: &str, material: &KeyMaterial) -> laravel::Result<Option<String>> {
    match wallet_item(owner, kind).await? {
        Some(item) => Ok(Some(
            keys::decrypt_field(&item.value_encrypted, item.dek_id, material).await?,
        )),
        None => Ok(None),
    }
}

/// The record as the seeker sees it, with lifecycle guidance. `None` until they've saved one.
pub async fn load(owner: Uuid, crk: Vec<u8>) -> laravel::Result<Option<Value>> {
    let Some(record) = ClearanceRecord::find(owner).await? else {
        return Ok(None);
    };
    let material = KeyMaterial::crk(crk);
    let details: Details = match (&record.details_encrypted, record.dek_id) {
        (Some(encrypted), Some(dek_id)) => {
            serde_json::from_str(&keys::decrypt_field(encrypted, dek_id, &material).await?).unwrap_or_default()
        }
        _ => Details::default(),
    };
    let level = decrypt_item(owner, "clearance_level", &material)
        .await?
        .and_then(|raw| normalise_level(&raw));
    let csid = decrypt_item(owner, "clearance_id", &material).await?;

    Ok(Some(json!({
        "level": level,
        "levelLabel": level.map(level_label),
        "status": record.status,
        "sponsorType": record.sponsor_type,
        "sponsorName": details.sponsor_name,
        "grantedOn": details.granted_on,
        "lastRevalidatedOn": details.last_revalidated_on,
        "nextRevalidationOn": record.next_revalidation_on,
        "computedNextRevalidationOn": level.and_then(|l| next_revalidation(l, details.granted_on, details.last_revalidated_on)),
        "csid": csid,
        "changingEmployer": record.changing_employer,
        "remindersEnabled": record.reminders_enabled,
        "selfDeclared": true,
        "guidance": guidance(level, &record, today()),
    })))
}

/// Lapse warning, sponsor-handover checklist and the PV to TS-PA note.
pub fn guidance(level: Option<&str>, record: &ClearanceRecord, today: Date) -> Value {
    let inactive = record.status == ClearanceStatus::Inactive;
    let next = record.next_revalidation_on;
    let horizon = today.checked_add(12.months()).unwrap_or(today);
    let lapse = next
        .filter(|next| inactive && *next > today && *next <= horizon)
        .map(|next| {
            json!({
                "nextRevalidationOn": next,
                "daysLeft": (next - today).get_days(),
                "feeCents": level.and_then(vetting_fee_cents),
                "medianBusinessDays": level.and_then(median_business_days),
            })
        });
    json!({
        "lapseWarning": lapse,
        "lapsed": inactive && next.is_some_and(|next| next <= today),
        "showHandover": inactive || record.changing_employer,
        "pvTransition": level == Some("pv"),
    })
}

/// Copies the seeker's declared status onto an application that shared their clearance level,
/// sealed to the organisation like the application's answers.
pub async fn snapshot_for_submission(candidate_account_id: Uuid, submission_id: Uuid) -> laravel::Result<()> {
    let Some(record) = ClearanceRecord::find(candidate_account_id).await? else {
        return Ok(());
    };
    // Only when the seeker chose to share their clearance level on this application...
    let shared = db::query!(
        "SELECT 1 FROM wallet_shares ws JOIN wallet_items w ON w.id = ws.wallet_item_id
         WHERE ws.submission_id = {submission_id} AND w.type = 'clearance_level'"
    )
    .select_one()
    .await?;
    if shared.is_none() {
        return Ok(());
    }
    let org_id: Option<Uuid> = db::query!(
        "SELECT r.org_id FROM submissions s JOIN requests r ON r.id = s.request_id
         WHERE s.id = {submission_id} AND s.candidate_account_id = {candidate_account_id}"
    )
    .scalar()
    .await?;
    let Some(org_id) = org_id else { return Ok(()) };
    let vault_key = keys::active_vault("organisation", org_id)
        .await?
        .ok_or_else(|| laravel::Error::msg("Organisation has no active key."))?;

    let snapshot = json!({
        "status": record.status,
        "sponsorType": record.sponsor_type,
        "nextRevalidationOn": record.next_revalidation_on,
    });
    let (encrypted, dek_id) = keys::encrypt_field(
        &snapshot.to_string(),
        &WrapSpec::Sealed {
            recipient_public_key: vault_key.public_key.clone(),
            owner_type: "organisation".into(),
            owner_id: org_id,
            purpose: SNAPSHOT_PURPOSE.into(),
            key_version: vault_key.version,
        },
    )
    .await?;
    db::query!(
        "INSERT INTO submission_clearances (submission_id, value_encrypted, dek_id) VALUES ({submission_id}, {encrypted}, {dek_id})
         ON CONFLICT (submission_id) DO NOTHING"
    )
    .insert()
    .await?;
    Ok(())
}

// --- The role's requirement ---------------------------------------------------------------------

pub async fn set_requirement(
    ctx: &OrgContext,
    request_id: Uuid,
    required: Option<&str>,
    sponsor: &str,
) -> laravel::Result<()> {
    let required = match required.map(str::trim).filter(|r| !r.is_empty() && *r != "none") {
        Some(raw) => Some(normalise_level(raw).ok_or_else(|| refuse("Choose a supported clearance level."))?),
        None => None,
    };
    if !SPONSORS.contains(&sponsor) {
        return Err(refuse("Choose who can sponsor the clearance."));
    }
    let role = JobRequest::find(request_id)
        .await?
        .filter(|r| r.org_id == ctx.org_id && can_manage_request(ctx, &r.created_by))
        .ok_or_else(|| laravel::abort_with(404, "Request not found."))?;

    let id = role.id;
    db::query!("UPDATE requests SET clearance_required = {required}, clearance_sponsor = {sponsor} WHERE id = {id}")
        .update()
        .await?;
    crate::jobs::RefreshPoolSuggestions { request_id: id }
        .dispatch()
        .await?;
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            "request.clearance_updated",
            "request",
            Some(&id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

pub fn requirement(role: &JobRequest) -> Value {
    let required = role.clearance_required.as_deref().and_then(normalise_level);
    json!({
        "required": required,
        "requiredLabel": required.map(level_label),
        "sponsor": role.clearance_sponsor,
        "sponsorability": required.and_then(|r| sponsorability(r, &role.clearance_sponsor, today())),
    })
}

// --- A submission's clearance -----------------------------------------------------------------

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    status: ClearanceStatus,
    next_revalidation_on: Option<Date>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AttestationDetails {
    officer_name: String,
    note: Option<String>,
}

/// The declared level and status on one submission, assessed against the role, with any
/// attestation. Callers must already have passed the submission access gate.
pub async fn for_submission(
    submission_id: Uuid,
    role: &JobRequest,
    org_name: &str,
    material: &KeyMaterial,
) -> laravel::Result<Value> {
    let level_row = db::query!(
        "SELECT v.value_encrypted, v.dek_id FROM submission_values v JOIN request_fields f ON f.id = v.field_id
         WHERE v.submission_id = {submission_id} AND f.key = 'clearance_level'"
    )
    .select_one()
    .await?;
    let level = match level_row {
        Some(row) => keys::decrypt_field(
            &row.try_get::<String>("value_encrypted")?,
            row.try_get("dek_id")?,
            material,
        )
        .await
        .ok()
        .and_then(|raw| normalise_level(&raw)),
        None => None,
    };
    let snapshot_row =
        db::query!("SELECT value_encrypted, dek_id FROM submission_clearances WHERE submission_id = {submission_id}")
            .select_one()
            .await?;
    let snapshot: Option<Snapshot> = match snapshot_row {
        Some(row) => keys::decrypt_field(
            &row.try_get::<String>("value_encrypted")?,
            row.try_get("dek_id")?,
            material,
        )
        .await
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok()),
        None => None,
    };
    let required = role.clearance_required.as_deref().and_then(normalise_level);
    let status = snapshot.as_ref().map(|s| s.status);

    Ok(json!({
        "level": level,
        "levelLabel": level.map(level_label),
        "status": status,
        "nextRevalidationOn": snapshot.as_ref().and_then(|s| s.next_revalidation_on),
        "selfDeclared": true,
        "required": required,
        "assessment": required.map(|r| assess(r, level, status)),
        "attestation": attestation(submission_id, org_name, material).await?,
    }))
}

async fn attestation(submission_id: Uuid, org_name: &str, material: &KeyMaterial) -> laravel::Result<Option<Value>> {
    let row = db::query!(
        "SELECT a.confirmed_on, a.details_encrypted, a.dek_id, a.created_at, u.name AS recorded_by
         FROM clearance_attestations a JOIN \"user\" u ON u.id = a.attested_by WHERE a.submission_id = {submission_id}"
    )
    .select_one()
    .await?;
    let Some(row) = row else { return Ok(None) };
    let details: AttestationDetails = keys::decrypt_field(
        &row.try_get::<String>("details_encrypted")?,
        row.try_get("dek_id")?,
        material,
    )
    .await
    .ok()
    .and_then(|raw| serde_json::from_str(&raw).ok())
    .unwrap_or_default();

    Ok(Some(json!({
        "orgName": org_name,
        "confirmedOn": row.try_get::<Date>("confirmed_on")?,
        "officerName": details.officer_name,
        "note": details.note,
        "recordedBy": row.try_get::<String>("recorded_by")?,
        "recordedAt": row.try_get::<Timestamp>("created_at")?,
    })))
}

pub struct AttestationInput {
    pub officer_name: String,
    pub confirmed_on: Date,
    pub note: Option<String>,
}

/// Records that the organisation confirmed a submitted clearance with the sponsor's Security
/// Officer. Owners, admins and compliance only; replacing an attestation shreds the old one.
pub async fn attest(ctx: &OrgContext, submission_id: Uuid, input: AttestationInput) -> laravel::Result<()> {
    if !rbac::can_attest_clearance(ctx.role) {
        return Err(laravel::abort_with(403, "Your role does not allow this action."));
    }
    assert_submission_access(ctx, submission_id).await?;
    let officer_name = input.officer_name.trim().to_owned();
    if officer_name.is_empty() || officer_name.chars().count() > 120 {
        return Err(refuse("Enter the Security Officer's name (120 characters or fewer)."));
    }
    if input.confirmed_on > today() {
        return Err(refuse("The confirmation date can't be in the future."));
    }
    let details = AttestationDetails {
        officer_name,
        note: trimmed(input.note, 500)?,
    };

    let org_id = ctx.org_id;
    let vault_key = keys::active_vault("organisation", org_id)
        .await?
        .ok_or_else(|| laravel::Error::msg("Organisation has no active key."))?;
    let (encrypted, dek_id) = keys::encrypt_field(
        &serde_json::to_string(&details)?,
        &WrapSpec::Sealed {
            recipient_public_key: vault_key.public_key.clone(),
            owner_type: "organisation".into(),
            owner_id: org_id,
            purpose: ATTESTATION_PURPOSE.into(),
            key_version: vault_key.version,
        },
    )
    .await?;
    let previous: Option<Uuid> =
        db::query!("SELECT dek_id FROM clearance_attestations WHERE submission_id = {submission_id}")
            .scalar()
            .await?;
    let (user_id, confirmed_on, at) = (&ctx.user_id, input.confirmed_on, Timestamp::from(laravel::now()));
    db::query!(
        "INSERT INTO clearance_attestations (submission_id, org_id, attested_by, confirmed_on, details_encrypted, dek_id)
         VALUES ({submission_id}, {org_id}, {user_id}, {confirmed_on}, {encrypted}, {dek_id})
         ON CONFLICT (submission_id) DO UPDATE SET attested_by = EXCLUDED.attested_by, confirmed_on = EXCLUDED.confirmed_on,
           details_encrypted = EXCLUDED.details_encrypted, dek_id = EXCLUDED.dek_id, updated_at = {at}"
    )
    .insert()
    .await?;
    if let Some(old) = previous {
        keys::shred_data_key(old).await?;
    }

    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            "clearance.attested",
            "submission",
            Some(&submission_id.to_string()),
        )
        .org(org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

/// Shreds a submission's clearance snapshot and attestation; called when the submission purges.
pub async fn purge_submission(submission_id: Uuid) -> laravel::Result<()> {
    let keys_to_shred: Vec<Uuid> = db::query!(
        "SELECT dek_id FROM submission_clearances WHERE submission_id = {submission_id}
         UNION SELECT dek_id FROM clearance_attestations WHERE submission_id = {submission_id}"
    )
    .select()
    .await?
    .iter()
    .map(|r| r.try_get("dek_id"))
    .collect::<laravel::Result<_>>()?;
    for dek_id in keys_to_shred {
        keys::shred_data_key(dek_id).await?;
    }
    db::query!("DELETE FROM submission_clearances WHERE submission_id = {submission_id}")
        .delete()
        .await?;
    db::query!("DELETE FROM clearance_attestations WHERE submission_id = {submission_id}")
        .delete()
        .await?;
    Ok(())
}

// --- Revalidation reminders ---------------------------------------------------------------------

/// Inactive clearances whose holders are due a reminder they haven't had for this date.
pub async fn due_reminders(today: Date) -> laravel::Result<Vec<(Uuid, Date, i32)>> {
    let horizon = today.checked_add(12.months()).unwrap_or(today);
    let rows = db::query!(
        "SELECT candidate_account_id, next_revalidation_on FROM clearance_records
         WHERE status = 'inactive' AND reminders_enabled AND next_revalidation_on > {today} AND next_revalidation_on <= {horizon}"
    )
    .select()
    .await?;

    let mut due = Vec::new();
    for row in &rows {
        let (candidate, next): (Uuid, Date) = (
            row.try_get("candidate_account_id")?,
            row.try_get("next_revalidation_on")?,
        );
        let Some(months) = due_reminder(next, today) else {
            continue;
        };
        let sent = db::query!(
            "SELECT 1 FROM clearance_reminders
             WHERE candidate_account_id = {candidate} AND revalidation_on = {next} AND threshold_months = {months}"
        )
        .select_one()
        .await?;
        if sent.is_none() {
            due.push((candidate, next, months));
        }
    }
    Ok(due)
}

/// Sends one reminder, claimed per threshold in the same transaction so it goes once.
pub async fn send_reminder(candidate_account_id: Uuid, revalidation_on: Date, months: i32) -> laravel::Result<bool> {
    db::transaction(async |_| {
        let still_due = db::query!(
            "SELECT u.email FROM clearance_records c JOIN candidate_accounts a ON a.id = c.candidate_account_id
             JOIN \"user\" u ON u.id = a.user_id
             WHERE c.candidate_account_id = {candidate_account_id} AND c.status = 'inactive' AND c.reminders_enabled
               AND c.next_revalidation_on = {revalidation_on} AND u.erased_at IS NULL"
        )
        .scalar::<String>()
        .await?;
        let Some(email) = still_due else { return Ok(false) };

        let claimed = db::query!(
            "INSERT INTO clearance_reminders (candidate_account_id, revalidation_on, threshold_months)
             VALUES ({candidate_account_id}, {revalidation_on}, {months}) ON CONFLICT DO NOTHING RETURNING threshold_months"
        )
        .scalar::<i32>()
        .await?;
        if claimed.is_none() {
            return Ok(false);
        }

        mail::send(reminder_email(&email, revalidation_on, months)).await?;
        let actor = candidate_account_id.to_string();
        audit::record(Entry::new(
            ActorType::System,
            None,
            "clearance.reminder_sent",
            "clearance_record",
            Some(&actor),
        ))
        .await?;
        Ok(true)
    })
    .await
}

fn reminder_email(to: &str, revalidation_on: Date, months: i32) -> Email {
    let when = if months == 1 {
        "about a month".to_owned()
    } else {
        format!("about {months} months")
    };
    Email {
        to: to.to_owned(),
        subject: "Your inactive clearance lapses at its revalidation date".into(),
        heading: "Your clearance is due for revalidation".into(),
        body: format!(
            "You told Recruvault your security clearance is inactive, and its revalidation date is {} ({when} away). An inactive clearance lapses to expired at that date. A DISP member or Commonwealth agency can reactivate it quickly before then. After it expires you need a full new application: AGSVA fees are $810.91 (Baseline), $1,724.55 (NV1) or $3,445.45 (NV2), excluding GST, and median processing is about 21, 70 or 104 business days.",
            revalidation_on.strftime("%-d %B %Y")
        ),
        cta_label: Some("Review your clearance record".into()),
        cta_url: Some(crate::domain::tokens::app_url("/wallet")),
        footer_note: Some("You get these reminders because your clearance record is marked inactive. Turn them off on your clearance record at any time. Recruvault does not verify clearances.".into()),
        ..Email::default()
    }
}
