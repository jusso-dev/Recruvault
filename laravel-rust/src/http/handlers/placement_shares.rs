//! Sharing a contract placement's rate summary with the contractor.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::domain::placements;
use crate::models::User;

pub async fn store(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), None).await?;
    placements::share_with_candidate(&ctx, id).await?;
    inertia::flash("toast", "Rate summary shared with the contractor.")?;
    Ok(Redirect::back())
}
