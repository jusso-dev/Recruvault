//! Sharing a pricing pack with the candidate, as the DMP2 transparency clause requires.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::rfq;
use crate::models::User;

pub async fn store(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    rfq::share_pricing(&ctx, id, true).await?;
    inertia::flash("toast", "The candidate can now see their rate, margin, and end date.")?;
    Ok(Redirect::back())
}

pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    rfq::share_pricing(&ctx, id, false).await?;
    inertia::flash("toast", "Pricing is no longer shown to the candidate.")?;
    Ok(Redirect::back())
}
