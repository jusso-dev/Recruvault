//! The recruiter's Timesheets board: missing, awaiting approval, queried, and approved this week.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::timesheets;
use crate::http::shell;
use crate::models::User;

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::ExportData)).await?;
    let board = timesheets::board(&ctx).await?;
    Ok(inertia::render(
        "dashboard/Timesheets",
        props! {
            shell => shell::org(&ctx),
            board => board,
            canManage => ctx.can(Permission::RequestsCreate),
            approverReminderDays => timesheets::APPROVER_REMINDER_DAYS[1],
        },
    ))
}
