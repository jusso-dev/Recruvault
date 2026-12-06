use laravel::auth::{EmailVerification, InvalidVerificationLink, MustVerifyEmail};
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::url::InvalidSignature;

use crate::http::handlers::sessions::destination;
use crate::models::User;

/// The page a guest was heading for before signing in, or the user's workspace.
async fn intended(session: &Session, user: &User) -> laravel::Result<Redirect> {
    let next: Option<String> = session.pull("url.intended");
    // A link opened in a fresh browser leaves the link itself as the intended page, so the
    // sign-up's destination is lost. Before the install is claimed, a new account with no career
    // record is the first owner finishing setup...
    let next = next.filter(|path| !path.contains("/verify-email/"));
    if next.is_none() && !crate::domain::organisations::is_bootstrapped().await? {
        let user_id = &user.id;
        let has_record = laravel::db::query!("SELECT 1 FROM candidate_accounts WHERE user_id = {user_id}")
            .select_one()
            .await?
            .is_some();
        if !has_record && !user.is_org() {
            return Ok(Redirect::to("/setup"));
        }
    }
    Ok(Redirect::to(destination(user, next.as_deref())))
}

#[laravel::auth::page(verification_notice)]
pub async fn notice(Authenticated(user): Authenticated<User>, session: Session) -> Response {
    if user.has_verified_email() {
        return intended(&session, &user)
            .await
            .map(IntoResponse::into_response)
            .unwrap_or_else(IntoResponse::into_response);
    }

    inertia::render("auth/VerifyEmail", props! { email => &user.email }).into_response()
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    session: Session,
    verification: EmailVerification<User>,
) -> laravel::Result<Redirect> {
    if user.has_verified_email() {
        return intended(&session, &user).await;
    }

    crate::mail::send_verification(&verification, &user).await?;
    inertia::flash("toast", format!("Open the new link we sent to {}.", user.email))?;

    Ok(Redirect::back())
}

#[laravel::auth::page(verify_email)]
pub async fn verify(session: Session, verification: EmailVerification<User>) -> laravel::Result<Redirect> {
    match verification.verify().await {
        Ok(user) => Ok(intended(&session, &user)
            .await?
            .with("status", "Your email is verified.")),
        Err(error) if error.is::<InvalidSignature>() || error.is::<InvalidVerificationLink>() => {
            Ok(Redirect::to("/verify-email").with(
                "status",
                "That verification link has expired or is invalid. Please request a new one.",
            ))
        }
        Err(error) => Err(error),
    }
}
