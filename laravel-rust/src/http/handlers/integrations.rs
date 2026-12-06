//! API & MCP guides: how to connect an agent, and the caller's own keys.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::api::keys::{self, Owner};
use crate::http::shell;
use crate::models::User;

fn app_url() -> String {
    laravel::config().app.url.trim_end_matches('/').to_owned()
}

pub async fn org(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::ApiManage)).await?;
    let keys: Vec<_> = keys::list(Owner::Organisation, ctx.org_id, &ctx.user_id)
        .await?
        .into_iter()
        .filter(|k| k.mine)
        .collect();
    Ok(inertia::render(
        "Integrations",
        props! { shell => shell::org(&ctx), audience => "recruiter", appUrl => app_url(), keys => keys },
    ))
}

pub async fn seeker(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let (ctx, _) = guards::require_unlocked_candidate(Some(&user)).await?;
    let keys = keys::list(Owner::Candidate, ctx.candidate_account_id, &ctx.user_id).await?;
    Ok(inertia::render(
        "Integrations",
        props! { shell => shell::seeker(&ctx), audience => "candidate", appUrl => app_url(), keys => keys },
    ))
}
