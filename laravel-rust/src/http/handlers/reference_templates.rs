//! The organisation's referee questionnaire, edited by owners and admins.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::references::{self, QuestionInput};
use crate::http::shell;
use crate::models::User;

pub async fn edit(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::UsersManage)).await?;
    let questions = references::questions_for(ctx.org_id).await?;

    Ok(inertia::render(
        "dashboard/ReferenceQuestions",
        props! { shell => shell::org(&ctx), questions => questions },
    ))
}

#[laravel::input]
pub struct Question {
    #[validate(required, max_length(300))]
    pub label: String,
    #[validate(required, one_of("short_text", "long_text", "yes_no"))]
    pub kind: String,
    #[serde(default)]
    pub required: bool,
}

#[laravel::input]
#[validate(authenticated)]
pub struct Questions {
    #[validate(required, max_items(15))]
    pub questions: Vec<Question>,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<Questions>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::UsersManage)).await?;
    let questions = form
        .questions
        .into_iter()
        .map(|q| QuestionInput {
            label: q.label,
            kind: q.kind,
            required: q.required,
        })
        .collect();
    references::save_template(&ctx, questions).await?;
    inertia::flash("toast", "Reference questions saved. New referee requests use them.")?;
    Ok(Redirect::back())
}

pub async fn destroy(Authenticated(user): Authenticated<User>) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::UsersManage)).await?;
    references::reset_template(&ctx).await?;
    inertia::flash("toast", "Reference questions reset to the default.")?;
    Ok(Redirect::back())
}
