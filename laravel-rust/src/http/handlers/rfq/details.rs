//! A role's RFQ details, edited on the role page.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::rfq;
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateRfq {
    #[validate(required, max_length(50000))]
    pub rfq: String,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<UpdateRfq>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    rfq::save(&ctx, id, super::parse_form(&form.rfq)?).await?;
    inertia::flash("toast", "RFQ details saved.")?;
    Ok(Redirect::back())
}
