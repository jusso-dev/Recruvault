//! Submitting a timesheet period for the client's approval.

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
    timesheets::submit(&ctx, setup_id, end).await?;
    inertia::flash("toast", "Timesheet submitted. Your approver has been emailed a link.")?;
    Ok(Redirect::back())
}
