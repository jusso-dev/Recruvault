//! The candidate courtesy guarantee settings: owners and admins only.

use laravel::inertia;
use laravel::prelude::*;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::courtesy::{self, SettingsInput};
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateCourtesySettings {
    pub enabled: Option<String>,
    #[validate(required, min_value(1), max_value(60))]
    pub candidate_deadline_days: i32,
    #[validate(required, min_value(1), max_value(30))]
    pub reviewer_deadline_days: i32,
    #[validate(max_length(4000))]
    pub in_progress_template: Option<String>,
    #[validate(max_length(4000))]
    pub not_progressing_template: Option<String>,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<UpdateCourtesySettings>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::UsersManage)).await?;
    courtesy::update_settings(
        &ctx,
        SettingsInput {
            enabled: form.enabled.is_some(),
            candidate_deadline_days: form.candidate_deadline_days,
            reviewer_deadline_days: form.reviewer_deadline_days,
            in_progress_template: form.in_progress_template,
            not_progressing_template: form.not_progressing_template,
        },
    )
    .await?;
    inertia::flash("toast", "Courtesy guarantee saved.")?;
    Ok(Redirect::back())
}
