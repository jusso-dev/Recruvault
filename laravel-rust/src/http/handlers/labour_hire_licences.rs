//! The organisation's state labour hire licence register. Placements default their licence
//! number from it, and expiry reminders run from it.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::civil::Date;

use crate::access::guards;
use crate::domain::placements;
use crate::models::{AuState, User};

#[laravel::input]
#[validate(authenticated)]
pub struct StoreLicence {
    #[validate(required)]
    pub state: AuState,
    #[validate(required, max_length(64))]
    pub licence_number: String,
    #[validate(required)]
    pub expires_on: Date,
}

/// Adds or replaces the licence for one state.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<StoreLicence>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), None).await?;
    placements::save_licence(&ctx, form.state, &form.licence_number, form.expires_on).await?;
    inertia::flash("toast", "Licence saved.")?;
    Ok(Redirect::back())
}

pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), None).await?;
    placements::remove_licence(&ctx, id).await?;
    inertia::flash("toast", "Licence removed from the register.")?;
    Ok(Redirect::back())
}
