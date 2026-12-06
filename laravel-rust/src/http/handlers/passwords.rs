use laravel::auth::Passwords;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};

use crate::models::User;

const SENT: &str = "If that email has an account, we've sent it a reset link.";

#[laravel::input]
#[validate(anyone)]
pub struct ForgotPassword {
    #[transform(lowercase)]
    #[validate(required, email)]
    pub email: String,
}

#[laravel::input]
#[validate(anyone)]
pub struct ResetPassword {
    #[validate(required)]
    pub token: String,
    #[transform(lowercase)]
    #[validate(required, email)]
    pub email: String,
    #[validate(required, password, confirmed)]
    pub password: Password,
}

#[laravel::query]
pub struct ResetLink {
    #[default]
    pub email: String,
}

pub async fn create() -> Page {
    inertia::render("auth/ForgotPassword", props! {})
}

/// Three requests a minute per client, matching the old `/request-password-reset` rule.
pub async fn store(passwords: Passwords<User>, Valid(form): Valid<ForgotPassword>) -> laravel::Result<Redirect> {
    let key = format!("password-reset:{}", crate::http::RequestMeta::current().ip_or_marker());
    rate_limit::attempt(&key, Limit::per_minute(3)).await??;

    crate::mail::send_password_reset(&passwords, &form.email).await?;

    Ok(Redirect::back().with("status", SENT))
}

#[laravel::auth::page(reset_password)]
pub async fn edit(
    passwords: Passwords<User>,
    Params(token): Params<String>,
    Query(link): Query<ResetLink>,
) -> laravel::Result<Page> {
    let valid = passwords.validate(&link.email, &token).await?.is_some();

    Ok(inertia::render(
        "auth/ResetPassword",
        props! { token => token, email => link.email, valid => valid },
    ))
}

/// A reset logs the user out everywhere and leaves them to sign in again.
pub async fn update(passwords: Passwords<User>, Valid(form): Valid<ResetPassword>) -> laravel::Result<Redirect> {
    let key = format!(
        "password-reset-submit:{}",
        crate::http::RequestMeta::current().ip_or_marker()
    );
    rate_limit::attempt(&key, Limit::per_minute(5)).await??;

    passwords.reset(&form.email, &form.token, &form.password).await?;

    Ok(Redirect::to("/sign-in").with(
        "status",
        "Your password has been reset. Sign in with your new password.",
    ))
}
