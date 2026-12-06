//! The job seeker's "Who can represent me" grants. Revoking works while locked, like other
//! revocations.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::domain::representation;
use crate::models::User;

pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_candidate(Some(&user)).await?;
    representation::revoke(&ctx, user.email_verified, id).await?;
    inertia::flash("toast", "Representation consent revoked.")?;
    Ok(Redirect::back())
}
