//! Bulk "send reminder" from the Timesheets board.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::civil::Date;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::timesheets::{self, ReminderRequest};
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct SendReminders {
    /// `setupId:periodEnd` pairs for periods with nothing submitted.
    #[validate(max_items(200), each(max_length(60)))]
    #[serde(default)]
    pub missing: Vec<String>,
    #[validate(max_items(200))]
    #[serde(default)]
    pub awaiting: Vec<Uuid>,
}

fn parse_missing(items: &[String]) -> laravel::Result<Vec<(Uuid, Date)>> {
    items
        .iter()
        .map(|item| {
            let (setup, end) = item
                .split_once(':')
                .ok_or_else(|| laravel::abort_with(422, "Choose timesheets to remind."))?;
            Ok((
                setup
                    .parse()
                    .map_err(|_| laravel::abort_with(422, "Choose timesheets to remind."))?,
                end.parse()
                    .map_err(|_| laravel::abort_with(422, "Choose timesheets to remind."))?,
            ))
        })
        .collect()
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<SendReminders>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    if form.missing.is_empty() && form.awaiting.is_empty() {
        return Err(laravel::abort_with(422, "Choose timesheets to remind."));
    }
    let request = ReminderRequest {
        missing: parse_missing(&form.missing)?,
        awaiting: form.awaiting,
    };
    let sent = timesheets::send_reminders(&ctx, request).await?;
    let message = match sent {
        0 => "No reminders sent: each was already reminded today or has moved on.".to_owned(),
        1 => "1 reminder sent.".to_owned(),
        n => format!("{n} reminders sent."),
    };
    inertia::flash("toast", message)?;
    Ok(Redirect::back())
}
