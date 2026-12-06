use laravel::auth::{Auth, EmailVerification};
use laravel::config::Section;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::model::create;
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::validation::invalid;

use crate::config::recruvault::Recruvault;
use crate::http::handlers::sessions::safe_next_path;
use crate::models::User;

#[laravel::input]
#[validate(anyone)]
pub struct SignUp {
    #[validate(required, max_length(255))]
    pub name: String,
    #[transform(lowercase)]
    #[validate(required, email, max_length(255))]
    pub email: String,
    #[validate(required, password)]
    pub password: Password,
    /// A request, not a field: the server assigns `org` only when recruiter sign-up is open.
    pub account_type: Option<String>,
    pub next: Option<String>,
}

#[laravel::query]
pub struct SignUpQuery {
    #[serde(rename = "type")]
    pub account_type: Option<String>,
    pub next: Option<String>,
}

pub async fn create(Query(query): Query<SignUpQuery>, recruvault: Section<Recruvault>) -> Page {
    let allow = recruvault.allow_recruiter_signup;
    let initial = if allow && query.account_type.as_deref() == Some("org") {
        "org"
    } else {
        "seeker"
    };

    inertia::render(
        "auth/SignUp",
        props! {
            allowRecruiterSignup => allow,
            initialType => initial,
            next => safe_next_path(query.next.as_deref()),
        },
    )
}

pub async fn store(
    auth: Auth<User>,
    session: Session,
    verification: EmailVerification<User>,
    recruvault: Section<Recruvault>,
    Valid(form): Valid<SignUp>,
) -> laravel::Result<Redirect> {
    let key = format!("sign-up:{}", crate::http::RequestMeta::current().ip_or_marker());
    rate_limit::attempt(&key, Limit::per_minute(5)).await??;

    let wants_org = form.account_type.as_deref() == Some("org");
    if wants_org && !recruvault.allow_recruiter_signup {
        return Err(laravel::abort_with(403, "Recruiter self-registration is closed."));
    }

    let email = form.email.clone();
    if User::query().filter(User::email.eq(email.as_str())).exists().await? {
        invalid!(email => "An account with this email already exists. Sign in instead.");
    }

    let user = create!(User {
        id: User::new_id(),
        name: &form.name,
        email: &form.email,
        password: &form.password,
        account_type: if wants_org { "org" } else { "seeker" },
    })
    .await?;

    auth.login(&user).await?;
    crate::http::handlers::vault::mark_signed_in(&session);
    crate::mail::send_verification(&verification, &user).await?;

    let next = safe_next_path(form.next.as_deref()).unwrap_or_else(|| {
        if wants_org {
            "/onboarding".into()
        } else {
            "/overview".into()
        }
    });
    // Verification sends the user on to the page they were heading for...
    session.put("url.intended", next);

    Ok(Redirect::to("/verify-email"))
}
