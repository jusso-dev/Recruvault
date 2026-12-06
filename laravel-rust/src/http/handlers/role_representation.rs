//! A role's right-to-represent settings: the buyer's opportunity reference and whether
//! candidates must give representation consent.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::representation;
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateRepresentation {
    #[validate(max_length(64))]
    pub opportunity_ref: Option<String>,
    pub representation_required: Option<String>,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<UpdateRepresentation>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    representation::update_settings(
        &ctx,
        id,
        Some(form.opportunity_ref.as_deref()),
        Some(form.representation_required.is_some()),
    )
    .await?;
    inertia::flash("toast", "Representation settings saved.")?;
    Ok(Redirect::back())
}
