//! A recruiter asking the candidate for referees on one application.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::references;
use crate::models::User;

pub async fn store(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::SubmissionsViewOwn)).await?;
    references::request(&ctx, id).await?;
    inertia::flash("toast", "References requested. The candidate chooses who to nominate.")?;
    Ok(Redirect::back())
}
