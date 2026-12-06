//! The contractor's timesheets: their placements, one period's entry, and saving a draft.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::civil::Date;
use serde_json::json;

use crate::access::guards;
use crate::domain::timesheets::{self, DayInput};
use crate::http::shell;
use crate::models::User;

#[laravel::query]
pub struct PeriodQuery {
    pub period: Option<Date>,
}

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let ctx = guards::require_enrolled_candidate(Some(&user)).await?;
    let placements = timesheets::candidate_overview(&ctx).await?;
    Ok(inertia::render(
        "seeker/Timesheets",
        props! { shell => shell::seeker(&ctx), placements => placements },
    ))
}

pub async fn show(
    Authenticated(user): Authenticated<User>,
    Params(setup_id): Params<Uuid>,
    Query(query): Query<PeriodQuery>,
) -> laravel::Result<Page> {
    let ctx = guards::require_enrolled_candidate(Some(&user)).await?;
    let (setup, placement) = timesheets::setup_for_candidate(&ctx, setup_id).await?;
    let today = timesheets::today();
    let periods = timesheets::open_periods(&setup, today);
    let end = query
        .period
        .filter(|p| periods.contains(p))
        .or_else(|| periods.last().copied())
        .ok_or_else(|| laravel::abort_with(404, "No timesheet periods yet."))?;

    let mut history = Vec::new();
    for sheet in timesheets::revisions(setup.id, end).await? {
        history.push(timesheets::sheet_json(&setup, &sheet).await?);
    }

    Ok(inertia::render(
        "seeker/TimesheetPeriod",
        props! {
            shell => shell::seeker(&ctx),
            setupId => setup.id,
            roleTitle => placement.role_title,
            unit => setup.unit,
            dailyMax => setup.unit.daily_max(),
            expectedQuantity => setup.expected_quantity,
            period => json!({
                "end": end, "start": timesheets::period_start(end), "label": timesheets::period_label(end),
                "dates": timesheets::period_dates(end), "ended": end < today,
            }),
            periods => periods.iter().rev().map(|p| json!({ "end": p, "label": timesheets::period_label(*p) })).collect::<Vec<_>>(),
            revisions => history,
        },
    ))
}

#[laravel::input]
pub struct DayForm {
    #[validate(required)]
    pub date: Date,
    #[validate(max_length(10))]
    pub quantity: Option<String>,
    #[validate(max_length(500))]
    pub note: Option<String>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct SaveTimesheet {
    #[validate(max_items(7))]
    #[serde(default)]
    pub days: Vec<DayForm>,
}

pub fn day_inputs(days: Vec<DayForm>) -> laravel::Result<Vec<DayInput>> {
    days.into_iter()
        .map(|day| {
            let raw = day.quantity.as_deref().map(str::trim).unwrap_or_default();
            let quantity = if raw.is_empty() {
                0.0
            } else {
                raw.parse::<f64>()
                    .map_err(|_| laravel::abort_with(422, format!("Enter a number for {}.", day.date)))?
            };
            Ok(DayInput {
                date: day.date,
                quantity,
                note: day.note,
            })
        })
        .collect()
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params((setup_id, end)): Params<(Uuid, Date)>,
    Valid(form): Valid<SaveTimesheet>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_candidate(Some(&user)).await?;
    timesheets::save_draft(&ctx, setup_id, end, &day_inputs(form.days)?).await?;
    inertia::flash("toast", "Timesheet saved as a draft.")?;
    Ok(Redirect::back())
}
