//! A role's must-have criteria, as a sub-resource of the role.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::triage;
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateMustHaves {
    /// A clearance code, or blank to clear the criterion.
    #[validate(max_length(40))]
    pub min_clearance: Option<String>,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<UpdateMustHaves>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    triage::set_min_clearance(&ctx, id, form.min_clearance.as_deref()).await?;
    inertia::flash("toast", "Must-haves saved.")?;
    Ok(Redirect::back())
}
