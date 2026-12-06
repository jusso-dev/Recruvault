use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::validation::ValidRequest;

use crate::auth::users::upgrade_legacy_password;
use crate::crypto::unlock;
use crate::models::User;

#[laravel::input]
#[validate(anyone)]
pub struct SignIn {
    #[transform(lowercase)]
    #[validate(required, email)]
    pub email: String,
    #[validate(required)]
    pub password: Password,
    pub next: Option<String>,
}

#[laravel::query]
pub struct SignInQuery {
    pub next: Option<String>,
}

#[laravel::auth::page(login)]
pub async fn create(Query(query): Query<SignInQuery>) -> Page {
    inertia::render("auth/SignIn", props! { next => safe_next_path(query.next.as_deref()) })
}

/// Allows five failed attempts a minute per address and client, as better-auth's rule did.
pub async fn store(auth: Auth<User>, session: Session, form: ValidRequest<SignIn>) -> laravel::Result<Redirect> {
    let key = format!(
        "sign-in:{}|{}",
        form.email,
        crate::http::RequestMeta::current().ip_or_marker()
    );
    let limit = Limit::per_minute(5);
    rate_limit::check(&key, limit).await??;

    upgrade_legacy_password(&form.email, form.password.as_str()).await?;

    let user = match auth.attempt(&form.email, &form.password).await {
        Ok(user) => user,
        Err(error) => {
            rate_limit::hit(&key, limit).await?;
            return Err(error);
        }
    };
    rate_limit::clear(&key).await?;
    crate::http::handlers::vault::mark_signed_in(&session);

    // An explicit `next` wins; otherwise the page a guard sent them away from, such as an
    // emailed verification link opened while signed out.
    let intended = session
        .pull::<String>("url.intended")
        .and_then(|url| same_origin_path(&url));
    let next = form.next.as_deref().or(intended.as_deref());
    Ok(Redirect::to(destination(&user, next)))
}

pub async fn destroy(auth: Auth<User>, session: Session) -> laravel::Result<Redirect> {
    unlock::forget_session(&session.id()).await?;
    auth.logout().await?;

    Ok(Redirect::to("/"))
}

/// Laravel stores the intended page as an absolute URL; keep its path only when it's ours.
fn same_origin_path(url: &str) -> Option<String> {
    if url.starts_with('/') {
        return Some(url.to_owned());
    }
    let parsed = url::Url::parse(url).ok()?;
    let ours = url::Url::parse(&laravel::config().app.url).ok()?;
    if parsed.origin() != ours.origin() {
        return None;
    }
    Some(match parsed.query() {
        Some(query) => format!("{}?{query}", parsed.path()),
        None => parsed.path().to_owned(),
    })
}

/// Where a user lands after signing in: a safe `next` path, else their workspace.
pub fn destination(user: &User, next: Option<&str>) -> String {
    if let Some(next) = safe_next_path(next) {
        return next;
    }

    if user.is_org() {
        "/dashboard".into()
    } else {
        "/overview".into()
    }
}

/// Only same-site absolute paths survive, so `next` can't send anyone off-site. Browsers drop tab
/// and newline characters while parsing, so `/\t/evil.example` becomes `//evil.example`; strip
/// them first, then require the path to resolve on our own origin.
pub fn safe_next_path(next: Option<&str>) -> Option<String> {
    let cleaned: String = next?.chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    if !cleaned.starts_with('/') || cleaned.starts_with("//") || cleaned.starts_with("/\\") {
        return None;
    }

    let base = url::Url::parse("http://same-origin.invalid").expect("valid base");
    let resolved = base.join(&cleaned).ok().filter(|url| url.origin() == base.origin())?;
    let mut path = resolved.path().to_owned();
    if let Some(query) = resolved.query() {
        path.push('?');
        path.push_str(query);
    }
    if let Some(fragment) = resolved.fragment() {
        path.push('#');
        path.push_str(fragment);
    }

    Some(path)
}

#[cfg(test)]
mod tests {
    use super::safe_next_path;

    #[test]
    fn rejects_off_site_next_paths() {
        assert_eq!(safe_next_path(Some("/invite/abc")).as_deref(), Some("/invite/abc"));
        assert_eq!(safe_next_path(Some("//evil.example")), None);
        assert_eq!(safe_next_path(Some("/\\evil.example")), None);
        assert_eq!(safe_next_path(Some("https://evil.example")), None);
        assert_eq!(safe_next_path(Some("/\t/evil.example")), None);
        assert_eq!(safe_next_path(Some("/\n/evil.example")), None);
        assert_eq!(
            safe_next_path(Some("/roles?tab=saved#top")).as_deref(),
            Some("/roles?tab=saved#top")
        );
        assert_eq!(safe_next_path(None), None);
    }
}
