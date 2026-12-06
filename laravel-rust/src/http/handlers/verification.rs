use laravel::auth::{EmailVerification, InvalidVerificationLink, MustVerifyEmail};
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::url::InvalidSignature;

use crate::http::handlers::sessions::destination;
use crate::models::User;

/// The page a guest was heading for before signing in, or the user's workspace.
fn intended(session: &Session, user: &User) -> Redirect {
    let next: Option<String> = session.pull("url.intended");
    Redirect::to(destination(user, next.as_deref()))
}

#[laravel::auth::page(verification_notice)]
pub async fn notice(Authenticated(user): Authenticated<User>, session: Session) -> Response {
    if user.has_verified_email() {
        return intended(&session, &user).into_response();
    }

    inertia::render("auth/VerifyEmail", props! { email => &user.email }).into_response()
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    session: Session,
    verification: EmailVerification<User>,
) -> laravel::Result<Redirect> {
    if user.has_verified_email() {
        return Ok(intended(&session, &user));
    }

    crate::mail::send_verification(&verification, &user).await?;
    inertia::flash("toast", format!("Open the new link we sent to {}.", user.email))?;

    Ok(Redirect::back())
}

#[laravel::auth::page(verify_email)]
pub async fn verify(session: Session, verification: EmailVerification<User>) -> laravel::Result<Redirect> {
    match verification.verify().await {
        Ok(user) => Ok(intended(&session, &user).with("status", "Your email is verified.")),
        Err(error) if error.is::<InvalidSignature>() || error.is::<InvalidVerificationLink>() => {
            Ok(Redirect::to("/verify-email").with(
                "status",
                "That verification link has expired or is invalid. Please request a new one.",
            ))
        }
        Err(error) => Err(error),
    }
}
