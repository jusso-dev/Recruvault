//! Single-use email sign-in links. The link is a temporary signed URL carrying a random nonce;
//! the nonce's hash lives in the cache until the link is used, so each link works once.

use laravel::auth::Auth;
use laravel::cache;
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::url;

use crate::auth::users::Users;
use crate::crypto::keys::sha256_hex;
use crate::http::handlers::sessions::{destination, safe_next_path};
use crate::mail;
use crate::models::User;

const TTL_MINUTES: i64 = 10;

#[laravel::input]
#[validate(anyone)]
pub struct MagicLinkRequest {
    #[transform(lowercase)]
    #[validate(required, email)]
    pub email: String,
    pub next: Option<String>,
}

#[laravel::query]
pub struct MagicLinkQuery {
    #[default]
    pub email: String,
    #[default]
    pub nonce: String,
    pub next: Option<String>,
}

/// Responds the same whether or not the account exists. Three a minute per client.
pub async fn store(Valid(form): Valid<MagicLinkRequest>) -> laravel::Result<Redirect> {
    let key = format!("magic-link:{}", crate::http::RequestMeta::current().ip_or_marker());
    rate_limit::attempt(&key, Limit::per_minute(3)).await??;

    if let Some(user) = laravel::auth::UserProvider::find_for_login(&Users, &form.email).await? {
        let nonce = laravel::str::random(40);
        cache::put(&cache_key(&user.email, &nonce), true, TTL_MINUTES.minutes()).await?;

        let next = safe_next_path(form.next.as_deref()).unwrap_or_default();
        let link = url::temporary_signed_route(
            show,
            TTL_MINUTES.minutes(),
            [
                ("email", user.email.as_str()),
                ("nonce", nonce.as_str()),
                ("next", next.as_str()),
            ],
        )?;

        mail::send(mail::auth_email(
            &user.email,
            "Your sign-in link — Recruvault",
            "Sign in to Recruvault",
            "Use the button below to sign in. This link is single-use and expires shortly. Recruvault will never ask for your password by email.",
            "Sign in",
            &link,
        ))
        .await?;
    }

    Ok(Redirect::back().with(
        "status",
        "If that email has an account, we sent it a single-use sign-in link.",
    ))
}

/// Opening the link signs the user in and verifies their address, since only its owner holds it.
pub async fn show(auth: Auth<User>, session: Session, Query(link): Query<MagicLinkQuery>) -> laravel::Result<Redirect> {
    let expired = || {
        Ok(Redirect::to("/sign-in").with(
            "status",
            "That sign-in link has expired or was already used. Request a new one.",
        ))
    };

    if !cache::pull::<bool>(&cache_key(&link.email, &link.nonce))
        .await?
        .unwrap_or(false)
    {
        return expired();
    }
    let Some(mut user) = laravel::auth::UserProvider::find_for_login(&Users, &link.email).await? else {
        return expired();
    };

    if !user.email_verified {
        laravel::model::update!(user { email_verified: true }).await?;
    }
    auth.login(&user).await?;
    crate::http::handlers::vault::mark_signed_in(&session);

    Ok(Redirect::to(destination(&user, link.next.as_deref())))
}

fn cache_key(email: &str, nonce: &str) -> String {
    format!(
        "magic-link:{}",
        sha256_hex(&format!("{}|{nonce}", email.to_lowercase()))
    )
}
