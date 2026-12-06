//! The candidate's referees for one application: nominate with consent, or withdraw before the
//! referee responds.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::domain::references::{self, Nomination};
use crate::http::shell;
use crate::models::User;

pub async fn index(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Page> {
    let ctx = guards::require_candidate(Some(&user)).await?;
    let view = references::candidate_view(&ctx, id).await?;

    Ok(inertia::render(
        "seeker/Referees",
        props! { shell => shell::seeker(&ctx), application => view, noticeVersion => references::REFEREE_NOTICE_VERSION },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct NewReferee {
    #[validate(required, max_length(120))]
    pub name: String,
    #[validate(required, max_length(120))]
    pub relationship: String,
    #[validate(required, max_length(160))]
    pub organisation: String,
    #[validate(required, email, max_length(254))]
    pub email: String,
    #[validate(max_length(32))]
    pub phone: Option<String>,
    #[validate(accepted.message("Confirm that Recruvault may contact this referee about this application."))]
    #[serde(default)]
    pub consent: bool,
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<NewReferee>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_candidate(Some(&user)).await?;
    references::nominate(
        &ctx,
        id,
        Nomination {
            name: form.name,
            relationship: form.relationship,
            organisation: form.organisation,
            email: form.email,
            phone: form.phone,
            consent: form.consent,
        },
    )
    .await?;
    inertia::flash("toast", "Referee nominated. We'll email them a secure link.")?;
    Ok(Redirect::back())
}

pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let ctx = guards::require_candidate(Some(&user)).await?;
    references::withdraw(&ctx, id).await?;
    inertia::flash("toast", "Referee withdrawn. Their link no longer works.")?;
    Ok(Redirect::back())
}
