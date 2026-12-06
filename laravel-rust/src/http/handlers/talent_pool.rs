//! Talent pool actions: a job seeker's opt-ins, the signed renewal link, and a recruiter's
//! decisions on suggestions. Suggestions themselves render on the role page.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::json;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::job_alerts::comma_list;
use crate::domain::talent_pool::{self, Snapshot};
use crate::models::{Organisation, TalentPoolOptIn, User};

fn blank(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

#[laravel::input]
#[validate(authenticated)]
pub struct OptIn {
    #[validate(required, max_length(64))]
    pub org_id: String,
    #[validate(max_length(3000))]
    pub skills: Option<String>,
    #[validate(max_length(1500))]
    pub locations: Option<String>,
    #[validate(max_length(32))]
    pub clearance_level: Option<String>,
    #[validate(max_length(40))]
    pub availability: Option<String>,
}

/// "Keep me in mind for future roles at <org>".
pub async fn store(Authenticated(user): Authenticated<User>, Valid(form): Valid<OptIn>) -> laravel::Result<Redirect> {
    // Nothing encrypted is read or written, so a locked vault doesn't block the choice...
    let ctx = guards::require_candidate(Some(&user)).await?;
    let org_id: Uuid = form
        .org_id
        .parse()
        .map_err(|_| laravel::abort_with(404, "Organisation not found."))?;
    talent_pool::grant(
        &ctx,
        org_id,
        Snapshot {
            skills: comma_list(form.skills.as_deref().unwrap_or_default(), 30),
            locations: comma_list(form.locations.as_deref().unwrap_or_default(), 10),
            clearance_level: blank(form.clearance_level).map(|c| c.to_lowercase()),
            availability: blank(form.availability),
        },
    )
    .await?;
    inertia::flash(
        "toast",
        "Saved. This organisation can now consider you for future roles for 12 months.",
    )?;
    Ok(Redirect::back())
}

/// Renews for another 12 months from the seeker's own list.
pub async fn update(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let ctx = guards::require_candidate(Some(&user)).await?;
    talent_pool::renew(id, Some(ctx.candidate_account_id)).await?;
    inertia::flash("toast", "Renewed for another 12 months.")?;
    Ok(Redirect::back())
}

/// Withdrawal works while the vault is locked, like other revocations.
pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let ctx = guards::require_candidate(Some(&user)).await?;
    talent_pool::revoke(&ctx, id).await?;
    inertia::flash(
        "toast",
        "Withdrawn. This organisation can no longer find you in its talent pool.",
    )?;
    Ok(Redirect::back())
}

/// The emailed renewal link. Opening it only shows the choice, so a mail scanner that follows
/// links cannot renew consent on the person's behalf.
pub async fn renewal_page(Params(id): Params<Uuid>, request: Request) -> laravel::Result<Page> {
    let opt_in = TalentPoolOptIn::find(id).await?.ok_or_else(|| laravel::abort(404))?;
    let org = Organisation::find(opt_in.org_id)
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    let action = request
        .uri()
        .path_and_query()
        .map_or(request.path(), |p| p.as_str())
        .to_owned();

    Ok(inertia::render(
        "talent-pool/Renew",
        props! {
            action => action,
            orgName => org.name,
            expiresAt => opt_in.expires_at,
            withdrawn => opt_in.revoked_at.is_some(),
        },
    ))
}

pub async fn renew(Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    talent_pool::renew(id, None).await?;
    inertia::flash("toast", "Renewed for another 12 months.")?;
    Ok(Redirect::back())
}

// --- Recruiter actions ---------------------------------------------------------------------------

/// Re-matches the role against the pool now, rather than waiting for the next change.
pub async fn refresh(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    let found = talent_pool::refresh_for(&ctx, id).await?;
    let message = match found {
        0 => "No one in your talent pool fits this role yet.".to_owned(),
        1 => "1 person in your talent pool may fit.".to_owned(),
        n => format!("{n} people in your talent pool may fit."),
    };
    inertia::flash("toast", message)?;
    Ok(Redirect::back())
}

/// "Invite to apply": the role's secure link through the usual send flow.
pub async fn invite(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    talent_pool::invite(&ctx, id).await?;
    inertia::flash("toast", "Invited. The secure link is on its way.")?;
    Ok(Redirect::back())
}

/// "Not for this role".
pub async fn dismiss(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    talent_pool::dismiss(&ctx, id).await?;
    inertia::flash("toast", "Dismissed for this role.")?;
    Ok(Redirect::back())
}

#[laravel::input]
#[validate(authenticated)]
pub struct Clearance {
    #[validate(max_length(32))]
    pub clearance_required: Option<String>,
}

pub async fn update_clearance(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<Clearance>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    talent_pool::set_clearance_requirement(&ctx, id, form.clearance_required).await?;
    inertia::flash("toast", "Clearance requirement saved.")?;
    Ok(Redirect::back())
}

/// The seeker's opt-ins, and organisations they could join, for the Applications page.
pub async fn seeker_props(account: Uuid) -> laravel::Result<serde_json::Value> {
    Ok(json!({
        "optIns": talent_pool::list_for_candidate(account).await?,
        "eligible": talent_pool::eligible_organisations(account).await?,
        "defaults": talent_pool::default_snapshot(account).await?,
    }))
}
