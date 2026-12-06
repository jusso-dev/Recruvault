use laravel::auth::Auth;
use laravel::http::UploadedFile;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::domain::{retention, wallet};
use crate::jobs::MatchSubscription;
use crate::mail;
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct StoreItem {
    #[validate(required, max_length(64))]
    pub kind: String,
    #[validate(required, max_length(500))]
    pub value: String,
}

pub async fn store_item(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<StoreItem>,
) -> laravel::Result<Redirect> {
    let (ctx, vault) = guards::require_unlocked_candidate(Some(&user)).await?;
    wallet::upsert_item(&ctx, &vault, &form.kind, &form.value).await?;
    laravel::inertia::flash("toast", "Credential saved.")?;
    Ok(Redirect::back())
}

pub async fn destroy_item(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_candidate(Some(&user)).await?;
    wallet::delete_item(&ctx, id).await?;
    laravel::inertia::flash("toast", "Credential deleted.")?;
    Ok(Redirect::back())
}

#[laravel::input]
#[validate(authenticated)]
pub struct StoreDocument {
    #[validate(required, max_length(32))]
    pub kind: String,
    #[validate(required)]
    pub file: UploadedFile,
}

pub async fn store_document(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<StoreDocument>,
) -> laravel::Result<Redirect> {
    let (ctx, vault) = guards::require_unlocked_candidate(Some(&user)).await?;
    let bytes = form.file.bytes().await.map_err(laravel::Error::from)?;
    wallet::upload_document(&ctx, &vault, &form.kind, form.file.client_name(), bytes).await?;
    laravel::inertia::flash("toast", "Document uploaded.")?;
    Ok(Redirect::back())
}

pub async fn destroy_document(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_candidate(Some(&user)).await?;
    wallet::delete_document(&ctx, id).await?;
    laravel::inertia::flash("toast", "Document deleted.")?;
    Ok(Redirect::back())
}

pub async fn revoke_share(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_candidate(Some(&user)).await?;
    wallet::revoke_share(&ctx, id).await?;
    laravel::inertia::flash("toast", "Share withdrawn for future use.")?;
    Ok(Redirect::back())
}

pub async fn toggle_saved_role(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_candidate(Some(&user)).await?;
    let saved = wallet::toggle_saved_role(&ctx, id).await?;
    laravel::inertia::flash(
        "toast",
        if saved {
            "Role saved."
        } else {
            "Role removed from saved."
        },
    )?;
    Ok(Redirect::back())
}

pub async fn withdraw(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_candidate(Some(&user)).await?;
    wallet::withdraw(&ctx, id).await?;
    laravel::inertia::flash("toast", "Application withdrawn.")?;
    Ok(Redirect::back())
}

#[laravel::input]
#[validate(authenticated)]
pub struct Discovery {
    pub discoverable: Option<String>,
    #[validate(max_length(32))]
    pub clearance_level: Option<String>,
    #[validate(max_length(120))]
    pub location: Option<String>,
    #[validate(max_length(2000))]
    pub skills: Option<String>,
}

pub async fn update_discovery(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<Discovery>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_candidate(Some(&user)).await?;
    wallet::upsert_discovery(
        &ctx,
        wallet::DiscoveryInput {
            discoverable: form.discoverable.is_some(),
            clearance_level: form.clearance_level,
            location: form.location,
            skills: form.skills.unwrap_or_default(),
        },
    )
    .await?;
    laravel::inertia::flash("toast", "Discovery profile saved.")?;
    Ok(Redirect::back())
}

#[laravel::input]
#[validate(authenticated)]
pub struct Erase {
    #[validate(required)]
    pub confirm: String,
}

/// Job-seeker erasure: everything crypto-shredded, the account left as a tombstone.
pub async fn erase(auth: Auth<User>, Valid(form): Valid<Erase>) -> laravel::Result<Redirect> {
    if form.confirm != "DELETE" {
        laravel::validation::invalid!(confirm => "Type \"DELETE\" to confirm erasure.");
    }
    let user = auth.user().await?.ok_or(guards::Denied::SignIn)?;
    let ctx = guards::require_candidate(Some(&user)).await?;

    retention::erase_candidate(ctx.candidate_account_id).await?;
    mail::send(mail::erasure_confirmation(&ctx.user_email)).await?;
    auth.logout().await?;

    Ok(Redirect::to("/account-deleted"))
}

pub async fn deleted() -> laravel::inertia::Page {
    laravel::inertia::render("seeker/AccountDeleted", laravel::inertia::props! {})
}

/// Re-evaluates listed roles after the seeker changes alert preferences.
pub async fn rematch(candidate_account_id: Uuid) -> laravel::Result<()> {
    MatchSubscription { candidate_account_id }.dispatch().await?;
    Ok(())
}
