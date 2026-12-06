//! Enabling timesheets on a placed submission, and changing its approver or period.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::civil::Date;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::timesheets::{self, SetupInput};
use crate::models::{TimesheetUnit, User};

#[laravel::input]
#[validate(authenticated)]
pub struct TimesheetSetupForm {
    #[validate(required, max_length(120))]
    pub approver_name: String,
    #[validate(required, email, max_length(254))]
    pub approver_email: String,
    #[validate(required, min_value(1), max_value(7))]
    pub period_end_weekday: i32,
    #[validate(required)]
    pub unit: TimesheetUnit,
    #[validate(max_length(10))]
    pub expected_quantity: Option<String>,
    pub starts_on: Option<Date>,
}

impl TimesheetSetupForm {
    pub fn into_input(self) -> laravel::Result<SetupInput> {
        let expected = match self.expected_quantity.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(raw) => Some(
                raw.parse::<f64>()
                    .map_err(|_| laravel::abort_with(422, "Enter the expected quantity as a number."))?,
            ),
        };
        Ok(SetupInput {
            approver_name: self.approver_name,
            approver_email: self.approver_email,
            period_end_weekday: self.period_end_weekday,
            unit: self.unit,
            expected_quantity: expected,
            starts_on: self.starts_on,
        })
    }
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(submission_id): Params<Uuid>,
    Valid(form): Valid<TimesheetSetupForm>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    timesheets::enable(&ctx, submission_id, form.into_input()?).await?;
    inertia::flash("toast", "Timesheet settings saved.")?;
    Ok(Redirect::back())
}
