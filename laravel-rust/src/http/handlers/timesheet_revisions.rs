//! Correcting an approved timesheet: a new revision that needs approval again.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::civil::Date;

use crate::access::guards;
use crate::domain::timesheets;
use crate::models::User;

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params((setup_id, end)): Params<(Uuid, Date)>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_candidate(Some(&user)).await?;
    timesheets::start_correction(&ctx, setup_id, end).await?;
    inertia::flash(
        "toast",
        "Correction started. The approved timesheet stays on record until the correction is approved.",
    )?;
    Ok(Redirect::back())
}
