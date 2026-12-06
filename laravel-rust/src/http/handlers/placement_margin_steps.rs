//! A contract placement's scheduled margin step-downs: add one, confirm it's applied, or remove a
//! step that hasn't happened.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::civil::Date;

use crate::access::guards;
use crate::domain::placements::{self, parse_basis_points};
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct StoreStep {
    #[validate(required)]
    pub effective_on: Date,
    #[validate(required, max_length(8))]
    pub margin_percent: String,
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params(placement_id): Params<Uuid>,
    Valid(form): Valid<StoreStep>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), None).await?;
    let margin = parse_basis_points(&form.margin_percent)
        .ok_or_else(|| laravel::abort_with(400, "Enter a margin between 0% and 100%."))?;
    placements::add_step(&ctx, placement_id, form.effective_on, margin).await?;
    inertia::flash("toast", "Margin step scheduled.")?;
    Ok(Redirect::back())
}

/// Confirms the new margin is in place.
pub async fn update(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), None).await?;
    placements::confirm_step(&ctx, id).await?;
    inertia::flash("toast", "Margin step confirmed as applied.")?;
    Ok(Redirect::back())
}

pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), None).await?;
    placements::remove_step(&ctx, id).await?;
    inertia::flash("toast", "Margin step removed.")?;
    Ok(Redirect::back())
}
