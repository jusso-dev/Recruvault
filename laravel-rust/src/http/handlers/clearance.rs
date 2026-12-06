//! The clearance lifecycle on the web: the seeker's self-declared record, a role's clearance
//! requirement, and the Security Officer attestation on a submission.

use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::civil::Date;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::clearance::{self, AttestationInput, RecordInput};
use crate::models::{ClearanceSponsorType, ClearanceStatus, User};

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateRecord {
    #[validate(required, max_length(16))]
    pub level: String,
    #[validate(required)]
    pub status: ClearanceStatus,
    #[validate(required)]
    pub sponsor_type: ClearanceSponsorType,
    #[validate(max_length(160))]
    pub sponsor_name: Option<String>,
    #[validate(date)]
    pub granted_on: Option<Date>,
    #[validate(date)]
    pub last_revalidated_on: Option<Date>,
    #[validate(date)]
    pub next_revalidation_on: Option<Date>,
    #[validate(max_length(64))]
    pub csid: Option<String>,
    pub changing_employer: Option<String>,
    pub reminders_enabled: Option<String>,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<UpdateRecord>,
) -> laravel::Result<Redirect> {
    let (ctx, vault) = guards::require_unlocked_candidate(Some(&user)).await?;
    clearance::save(
        &ctx,
        &vault,
        RecordInput {
            level: form.level,
            status: form.status,
            sponsor_type: form.sponsor_type,
            sponsor_name: form.sponsor_name,
            granted_on: form.granted_on,
            last_revalidated_on: form.last_revalidated_on,
            next_revalidation_on: form.next_revalidation_on,
            csid: form.csid,
            changing_employer: form.changing_employer.is_some(),
            reminders_enabled: form.reminders_enabled.is_some(),
        },
    )
    .await?;
    laravel::inertia::flash("toast", "Clearance record saved.")?;
    Ok(Redirect::back())
}

pub async fn destroy(Authenticated(user): Authenticated<User>) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_candidate(Some(&user)).await?;
    clearance::remove(&ctx).await?;
    laravel::inertia::flash("toast", "Clearance record removed.")?;
    Ok(Redirect::back())
}

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateRequirement {
    #[validate(max_length(16))]
    pub clearance_required: Option<String>,
    #[validate(required, max_length(16))]
    pub clearance_sponsor: String,
}

pub async fn update_requirement(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<UpdateRequirement>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    clearance::set_requirement(&ctx, id, form.clearance_required.as_deref(), &form.clearance_sponsor).await?;
    laravel::inertia::flash("toast", "Clearance requirement saved.")?;
    Ok(Redirect::back())
}

#[laravel::input]
#[validate(authenticated)]
pub struct StoreAttestation {
    #[validate(required, max_length(120))]
    pub officer_name: String,
    #[validate(required, date)]
    pub confirmed_on: Date,
    #[validate(max_length(500))]
    pub note: Option<String>,
}

pub async fn attest(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<StoreAttestation>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), None).await?;
    clearance::attest(
        &ctx,
        id,
        AttestationInput {
            officer_name: form.officer_name,
            confirmed_on: form.confirmed_on,
            note: form.note,
        },
    )
    .await?;
    laravel::inertia::flash("toast", "Security Officer confirmation recorded.")?;
    Ok(Redirect::back())
}
