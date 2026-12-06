//! Binds an unlocked customer key to one browser session. The database holds the key wrapped
//! under a secret that only the browser's `rv_vault_wrap` cookie carries, so neither a database
//! copy nor a stolen cookie alone opens the vault.

use laravel::context;
use laravel::cookie::{Cookie, SameSite};
use laravel::db;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::crypto::vault;

pub const COOKIE: &str = "rv_vault_wrap";
const SECRET_KEY: &str = "vault.cookie_secret";
const SESSION_KEY: &str = "vault.session_id";

/// Web middleware: makes this request's unlock cookie and session ID available to key lookups
/// deep inside actions, the way the TypeScript app read them from `next/headers`.
#[laravel::http::middleware]
pub async fn share_vault_unlock(request: Request, next: laravel::http::Next) -> Response {
    if let Some(secret) = request.cookie(COOKIE).filter(|secret| is_valid_secret(secret)) {
        context::add_hidden(SECRET_KEY, secret);
    }
    if let Ok(session) = request.session() {
        context::add_hidden(SESSION_KEY, session.id());
    }

    next.run(request).await
}

fn is_valid_secret(secret: &str) -> bool {
    vault::from_b64url(secret).is_ok_and(|bytes| bytes.len() == 32)
}

/// The cookie secret for this request, and the cookie to set when the browser has none yet.
pub fn cookie_secret() -> (String, Option<Cookie>) {
    if let Some(existing) = context::get_hidden::<String>(SECRET_KEY) {
        return (existing, None);
    }

    let created = vault::new_unlock_cookie_secret();
    context::add_hidden(SECRET_KEY, created.clone());
    let secure = laravel::config().app.env.is_production();
    let cookie = Cookie::new(COOKIE, created.clone())
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(secure)
        .path("/");

    (created, Some(cookie))
}

pub fn current_session_id() -> Option<String> {
    context::get_hidden(SESSION_KEY)
}

pub async fn establish(vault_key_id: Uuid, crk: &[u8], expires_at: Timestamp) -> laravel::Result<Option<Cookie>> {
    let session_id = current_session_id().ok_or_else(|| laravel::Error::msg("No session to unlock."))?;
    let (secret, cookie) = cookie_secret();
    let wrapped = vault::wrap_unlock_cookie(&secret, crk).map_err(|error| laravel::Error::msg(error.0))?;

    db::query!(
        "INSERT INTO vault_unlocks (vault_key_id, session_id, wrapped_crk, expires_at)
         VALUES ({vault_key_id}, {session_id}, {wrapped}, {expires_at})
         ON CONFLICT (session_id, vault_key_id) DO UPDATE SET wrapped_crk = EXCLUDED.wrapped_crk, expires_at = EXCLUDED.expires_at"
    )
    .insert()
    .await?;

    Ok(cookie)
}

pub async fn read_unlocked_customer_key(owner_type: &str, owner_id: Uuid) -> laravel::Result<Option<Vec<u8>>> {
    let (Some(secret), Some(session_id)) = (context::get_hidden::<String>(SECRET_KEY), current_session_id()) else {
        return Ok(None);
    };

    let row = db::query!(
        "SELECT u.wrapped_crk, u.expires_at, k.verifier FROM vault_unlocks u
         JOIN vault_keys k ON k.id = u.vault_key_id
         WHERE u.session_id = {session_id} AND k.owner_type = {owner_type} AND k.owner_id = {owner_id} AND k.status = 'active'"
    )
    .select_one()
    .await?;

    let Some(row) = row else { return Ok(None) };
    let expires_at: Timestamp = row.try_get("expires_at")?;
    if expires_at <= laravel::now().into() {
        return Ok(None);
    }

    let wrapped: String = row.try_get("wrapped_crk")?;
    let verifier: String = row.try_get("verifier")?;
    let Ok(crk) = vault::open_unlock_cookie(&secret, &wrapped) else {
        return Ok(None);
    };

    Ok(vault::verifier_matches(&crk, owner_type, &owner_id.to_string(), &verifier).then_some(crk))
}

/// Drops this session's unlocks, as on sign-out.
pub async fn forget_session(session_id: &str) -> laravel::Result<()> {
    db::query!("DELETE FROM vault_unlocks WHERE session_id = {session_id}")
        .delete()
        .await?;
    Ok(())
}
