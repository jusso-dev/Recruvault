use laravel::auth::Auth;
use laravel::prelude::*;
use serde::Deserialize;
use webauthn_rs::prelude::{PublicKeyCredential, RegisterPublicKeyCredential};

use crate::auth::passkeys;
use crate::http::handlers::sessions::{destination, safe_next_path};
use crate::models::User;

#[derive(Deserialize)]
pub struct Registration {
    pub credential: RegisterPublicKeyCredential,
    pub name: Option<String>,
}

#[derive(Deserialize)]
pub struct Assertion {
    pub credential: PublicKeyCredential,
    pub next: Option<String>,
}

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Json<serde_json::Value>> {
    let rows = passkeys::for_user(&user.id).await?;
    let list: Vec<_> = rows
        .iter()
        .map(|row| serde_json::json!({ "id": row.id, "name": row.name, "createdAt": row.created_at }))
        .collect();

    Ok(Json(serde_json::json!({ "passkeys": list })))
}

pub async fn create(
    Authenticated(user): Authenticated<User>,
    session: Session,
) -> laravel::Result<Json<serde_json::Value>> {
    let challenge = passkeys::start_registration(&user, &session).await?;
    Ok(Json(serde_json::to_value(challenge)?))
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    session: Session,
    Json(body): Json<serde_json::Value>,
) -> laravel::Result<Json<serde_json::Value>> {
    let body: Registration = crate::http::decode(body)?;
    let name = body
        .name
        .map(|name| name.trim().chars().take(80).collect::<String>())
        .filter(|name| !name.is_empty());
    let row = passkeys::finish_registration(&user, &session, body.credential, name).await?;

    Ok(Json(serde_json::json!({ "id": row.id, "name": row.name })))
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<String>,
) -> laravel::Result<Redirect> {
    laravel::abort_unless(passkeys::destroy(&user, &id).await?, 404)?;
    Ok(Redirect::back())
}

/// Starts a usernameless passkey sign-in for a guest.
pub async fn challenge(session: Session) -> laravel::Result<Json<serde_json::Value>> {
    Ok(Json(serde_json::to_value(passkeys::start_authentication(&session)?)?))
}

pub async fn authenticate(
    auth: Auth<User>,
    session: Session,
    Json(body): Json<serde_json::Value>,
) -> laravel::Result<Json<serde_json::Value>> {
    let body: Assertion = crate::http::decode(body)?;
    let user = passkeys::finish_authentication(&session, body.credential).await?;
    auth.login(&user).await?;
    crate::http::handlers::vault::mark_signed_in(&session);

    let next = destination(&user, safe_next_path(body.next.as_deref()).as_deref());
    Ok(Json(serde_json::json!({ "redirect": next })))
}
