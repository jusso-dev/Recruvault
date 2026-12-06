//! A recruiter's call on one integrity signal: reviewed, or dismissed with a note.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::domain::signals;
use crate::models::{SignalStatus, User};

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateSignal {
    pub status: SignalStatus,
    #[validate(max_length(1000))]
    pub note: Option<String>,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params((id, signal)): Params<(Uuid, Uuid)>,
    Valid(form): Valid<UpdateSignal>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), None).await?;
    signals::review(&ctx, id, signal, form.status, form.note.as_deref()).await?;
    let message = match form.status {
        SignalStatus::Dismissed => "Signal dismissed.",
        _ => "Signal marked reviewed.",
    };
    inertia::flash("toast", message)?;
    Ok(Redirect::back())
}
