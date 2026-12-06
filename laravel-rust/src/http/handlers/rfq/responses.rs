//! Saving a criterion response as a draft.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::rfq::{self, Authorship};
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct SaveResponse {
    #[validate(required, max_length(20000))]
    pub body: String,
    #[validate(required, one_of("human", "ai_assisted"))]
    pub authorship: String,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params((submission, criterion)): Params<(Uuid, Uuid)>,
    Valid(form): Valid<SaveResponse>,
) -> laravel::Result<Redirect> {
    let (ctx, vault) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    let authorship = if form.authorship == "ai_assisted" {
        Authorship::AiAssisted
    } else {
        Authorship::Human
    };
    rfq::save_response(&ctx, &vault, submission, criterion, &form.body, authorship).await?;
    inertia::flash("toast", "Draft saved. It needs a sign-off before it is final.")?;
    Ok(Redirect::back())
}
