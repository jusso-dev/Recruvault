//! A named human sign-off that makes a criterion response final.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::rfq;
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct SignOff {
    #[validate(required, max_length(120))]
    pub signer_name: String,
    #[validate(accepted)]
    pub confirm: String,
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params((submission, criterion)): Params<(Uuid, Uuid)>,
    Valid(form): Valid<SignOff>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    rfq::sign_off(&ctx, submission, criterion, &form.signer_name).await?;
    inertia::flash("toast", "Response signed off and marked final.")?;
    Ok(Redirect::back())
}
