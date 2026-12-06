use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::api::keys::{self, Owner};
use crate::api::scopes;
use crate::audit::{self, Entry};
use crate::http::RequestMeta;
use crate::models::{ActorType, User};

const SIGNED_IN_AT: &str = "auth.signed_in_at";

#[laravel::input]
#[validate(authenticated)]
pub struct NewKey {
    #[validate(max_length(80))]
    pub name: Option<String>,
    #[serde(default)]
    pub scopes: Vec<String>,
    pub ttl_days: Option<i64>,
    pub password: Option<Password>,
}

/// Creating or rotating a key needs a sign-in in the last 15 minutes, or the password.
async fn confirm_recent(auth: &Auth<User>, session: &Session, password: Option<&Password>) -> laravel::Result<()> {
    if keys::recent_enough(session.get(SIGNED_IN_AT)) {
        return Ok(());
    }
    let Some(password) = password else {
        return Err(laravel::abort_with(
            422,
            "Enter your password, or sign in again, before managing API keys.",
        ));
    };
    if !auth.check_password(password).await? {
        laravel::validation::invalid!(password => "That password is not correct.");
    }
    Ok(())
}

async fn audit_key(
    org_id: Option<Uuid>,
    actor: ActorType,
    actor_id: &str,
    action: &str,
    target_type: &str,
    id: Uuid,
) -> laravel::Result<()> {
    let mut entry =
        Entry::new(actor, Some(actor_id), action, target_type, Some(&id.to_string())).meta(&RequestMeta::current());
    entry.org_id = org_id;
    audit::record(entry).await
}

/// The plaintext is flashed once, for this page view only; it's never stored.
fn reveal(key: String) -> laravel::Result<Redirect> {
    inertia::flash("apiKey", key)?;
    Ok(Redirect::back())
}

pub async fn store_org(auth: Auth<User>, session: Session, Valid(form): Valid<NewKey>) -> laravel::Result<Redirect> {
    let user = auth.user().await?.ok_or(guards::Denied::SignIn)?;
    let (ctx, vault) = guards::require_unlocked_org(Some(&user), Some(Permission::ApiManage)).await?;
    confirm_recent(&auth, &session, form.password.as_ref()).await?;

    let name = form.name.unwrap_or_default();
    let issued = keys::issue(
        Owner::Organisation,
        ctx.org_id,
        &ctx.user_id,
        &name,
        &form.scopes,
        form.ttl_days.unwrap_or(scopes::DEFAULT_TTL_DAYS),
        &vault.crk,
        vault.vault_key_id,
        None,
    )
    .await?;
    audit_key(
        Some(ctx.org_id),
        ActorType::OrgUser,
        &ctx.user_id,
        "api_key.created",
        "api_key",
        issued.id,
    )
    .await?;
    reveal(issued.key)
}

pub async fn rotate_org(
    auth: Auth<User>,
    session: Session,
    Params(id): Params<Uuid>,
    Valid(form): Valid<NewKey>,
) -> laravel::Result<Redirect> {
    let user = auth.user().await?.ok_or(guards::Denied::SignIn)?;
    let (ctx, vault) = guards::require_unlocked_org(Some(&user), Some(Permission::ApiManage)).await?;
    confirm_recent(&auth, &session, form.password.as_ref()).await?;

    let (name, granted) = keys::existing(Owner::Organisation, ctx.org_id, &ctx.user_id, id).await?;
    let issued = keys::issue(
        Owner::Organisation,
        ctx.org_id,
        &ctx.user_id,
        &name,
        &granted,
        form.ttl_days.unwrap_or(scopes::DEFAULT_TTL_DAYS),
        &vault.crk,
        vault.vault_key_id,
        Some(id),
    )
    .await?;
    audit_key(
        Some(ctx.org_id),
        ActorType::OrgUser,
        &ctx.user_id,
        "api_key.rotated",
        "api_key",
        issued.id,
    )
    .await?;
    reveal(issued.key)
}

pub async fn destroy_org(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_org(Some(&user), Some(Permission::ApiManage)).await?;
    keys::revoke_org_key(&ctx, id).await?;
    inertia::flash("toast", "API key revoked.")?;
    Ok(Redirect::back())
}

pub async fn store_candidate(
    auth: Auth<User>,
    session: Session,
    Valid(form): Valid<NewKey>,
) -> laravel::Result<Redirect> {
    let user = auth.user().await?.ok_or(guards::Denied::SignIn)?;
    let (ctx, vault) = guards::require_unlocked_candidate(Some(&user)).await?;
    confirm_recent(&auth, &session, form.password.as_ref()).await?;

    let name = form.name.unwrap_or_default();
    let owner = ctx.candidate_account_id;
    let issued = keys::issue(
        Owner::Candidate,
        owner,
        &ctx.user_id,
        &name,
        &form.scopes,
        form.ttl_days.unwrap_or(scopes::DEFAULT_TTL_DAYS),
        &vault.crk,
        vault.vault_key_id,
        None,
    )
    .await?;
    audit_key(
        None,
        ActorType::Candidate,
        &owner.to_string(),
        "candidate_api_key.created",
        "candidate_api_key",
        issued.id,
    )
    .await?;
    reveal(issued.key)
}

pub async fn rotate_candidate(
    auth: Auth<User>,
    session: Session,
    Params(id): Params<Uuid>,
    Valid(form): Valid<NewKey>,
) -> laravel::Result<Redirect> {
    let user = auth.user().await?.ok_or(guards::Denied::SignIn)?;
    let (ctx, vault) = guards::require_unlocked_candidate(Some(&user)).await?;
    confirm_recent(&auth, &session, form.password.as_ref()).await?;

    let owner = ctx.candidate_account_id;
    let (name, granted) = keys::existing(Owner::Candidate, owner, &ctx.user_id, id).await?;
    let issued = keys::issue(
        Owner::Candidate,
        owner,
        &ctx.user_id,
        &name,
        &granted,
        form.ttl_days.unwrap_or(scopes::DEFAULT_TTL_DAYS),
        &vault.crk,
        vault.vault_key_id,
        Some(id),
    )
    .await?;
    audit_key(
        None,
        ActorType::Candidate,
        &owner.to_string(),
        "candidate_api_key.rotated",
        "candidate_api_key",
        issued.id,
    )
    .await?;
    reveal(issued.key)
}

pub async fn destroy_candidate(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_candidate(Some(&user)).await?;
    keys::revoke_candidate_key(&ctx, id).await?;
    inertia::flash("toast", "API key revoked.")?;
    Ok(Redirect::back())
}

pub fn scope_options(owner: Owner) -> Vec<serde_json::Value> {
    let list: &[&str] = if owner == Owner::Organisation {
        &scopes::ORG
    } else {
        &scopes::CANDIDATE
    };
    list.iter()
        .map(|s| serde_json::json!({ "scope": s, "description": scopes::description(s) }))
        .collect()
}
