//! A reviewer's recommendation on an application shared with them.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::courtesy;
use crate::models::{Recommendation, User};

#[laravel::input]
#[validate(authenticated)]
pub struct StoreFeedback {
    #[validate(required)]
    pub recommendation: Recommendation,
    #[validate(max_length(2000))]
    pub note: Option<String>,
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<StoreFeedback>,
) -> laravel::Result<Redirect> {
    let (ctx, vault) = guards::require_unlocked_org(Some(&user), Some(Permission::SubmissionsViewShared)).await?;
    courtesy::record_feedback(&ctx, &vault, id, form.recommendation, form.note.as_deref()).await?;
    inertia::flash("toast", "Your recommendation was recorded.")?;
    Ok(Redirect::back())
}
