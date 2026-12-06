//! The client approver's emailed link: no account, one decision. The page shows only the
//! contractor's first name, the role, the period and the daily breakdown.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};

use crate::domain::links::Closed;
use crate::domain::timesheets::{self, Decision};
use crate::http::RequestMeta;

fn reason(closed: Closed) -> &'static str {
    match closed {
        Closed::Revoked => "revoked",
        Closed::Completed => "completed",
        Closed::Expired => "expired",
        Closed::Invalid => "invalid",
    }
}

async fn throttle(bucket: &str) -> laravel::Result<()> {
    let key = format!("timesheet-link:{bucket}:{}", RequestMeta::current().ip_or_marker());
    rate_limit::attempt(&key, Limit::per_minute(30)).await??;
    Ok(())
}

pub async fn show(Params(token): Params<String>) -> laravel::Result<Page> {
    throttle("view").await?;
    let open = match timesheets::open_approval(&token).await? {
        Ok(open) => open,
        Err(closed) => {
            return Ok(inertia::render(
                "timesheets/Closed",
                props! { reason => reason(closed) },
            ));
        }
    };
    let view = timesheets::approval_view(&open).await?;
    Ok(inertia::render(
        "timesheets/Approve",
        props! { token => token, timesheet => view },
    ))
}

#[laravel::input]
#[validate(anyone)]
pub struct DecisionForm {
    #[validate(required, one_of("approve", "query"))]
    pub decision: String,
    #[validate(max_length(2000))]
    pub comment: Option<String>,
}

pub async fn update(Params(token): Params<String>, Valid(form): Valid<DecisionForm>) -> laravel::Result<Redirect> {
    throttle("decide").await?;
    let decision = match form.decision.as_str() {
        "approve" => Decision::Approve,
        _ => Decision::Query(form.comment.unwrap_or_default()),
    };
    let approve = matches!(decision, Decision::Approve);
    match timesheets::decide(&token, decision).await? {
        Ok(_) => {
            let message = if approve {
                "Timesheet approved. Thank you."
            } else {
                "Query sent. The contractor will correct and resubmit."
            };
            inertia::flash("toast", message)?;
            Ok(Redirect::to(format!("/t/{token}")))
        }
        Err(closed) => Err(laravel::abort_with(409, closed.message())),
    }
}
