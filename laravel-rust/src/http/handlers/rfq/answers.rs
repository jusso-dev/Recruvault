//! The organisation's reusable answer library.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::rfq;
use crate::http::shell;
use crate::models::User;

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    Ok(inertia::render(
        "dashboard/rfq/Answers",
        props! {
            shell => shell::org(&ctx),
            answers => rfq::library(&ctx).await?,
        },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct NewAnswer {
    #[validate(required, max_length(200))]
    pub title: String,
    #[validate(max_length(1000))]
    pub tags: Option<String>,
    #[validate(required, max_length(20000))]
    pub body: String,
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<NewAnswer>,
) -> laravel::Result<Redirect> {
    let (ctx, vault) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    rfq::save_answer(
        &ctx,
        &vault,
        &form.title,
        form.tags.as_deref().unwrap_or_default(),
        &form.body,
    )
    .await?;
    inertia::flash("toast", "Answer saved to the library.")?;
    Ok(Redirect::back())
}

pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    rfq::delete_answer(&ctx, id).await?;
    inertia::flash("toast", "Answer deleted.")?;
    Ok(Redirect::back())
}
