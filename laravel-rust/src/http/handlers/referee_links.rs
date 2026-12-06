//! The referee's secure link. Like a request link, nothing shows until the referee proves they
//! hold the nominated address with a one-time code; then they answer the questionnaire or
//! decline, and either closes the link.

use std::collections::HashMap;

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use serde_json::json;

use crate::domain::links::{self, Closed, OtpCheck, OtpIssue};
use crate::domain::references::{self, RefereePage};
use crate::http::RequestMeta;
use crate::http::handlers::links::mask_email;
use crate::mail::{self, OrgSender};
use crate::models::{AccessToken, Referee, TokenPurpose};

async fn find(token: &str) -> laravel::Result<Option<(AccessToken, Referee)>> {
    let Some(at) = links::find_with_purpose(token, TokenPurpose::RefereeLink).await? else {
        return Ok(None);
    };
    Ok(references::find_by_token(at.id).await?.map(|referee| (at, referee)))
}

fn closed_reason(closed: Closed) -> &'static str {
    match closed {
        Closed::Revoked => "revoked",
        Closed::Completed => "completed",
        Closed::Expired => "expired",
        Closed::Invalid => "invalid",
    }
}

fn closed_page(reason: &str) -> Page {
    inertia::render("references/Closed", props! { reason => reason })
}

pub async fn show(Params(token): Params<String>) -> laravel::Result<Page> {
    let Some((at, referee)) = find(&token).await? else {
        return Ok(closed_page("invalid"));
    };
    if let Err(closed) = links::check_open(&at) {
        return Ok(closed_page(closed_reason(closed)));
    }

    references::mark_opened(&referee).await?;
    let email = references::referee_email(&referee).await?;
    let page = references::page(referee).await?;
    Ok(inertia::render(
        "references/Verify",
        props! {
            token => token, orgName => page.org.name, roleTitle => page.role_title,
            candidateName => page.candidate, maskedEmail => mask_email(&email),
        },
    ))
}

async fn open(token: &str) -> laravel::Result<(AccessToken, Referee)> {
    let (at, referee) = find(token)
        .await?
        .ok_or_else(|| laravel::abort_with(422, Closed::Invalid.message()))?;
    links::check_open(&at).map_err(|closed| laravel::abort_with(422, closed.message()))?;
    Ok((at, referee))
}

pub async fn send_code(Params(token): Params<String>) -> laravel::Result<Redirect> {
    let key = format!("otp:request:{}", RequestMeta::current().ip_or_marker());
    rate_limit::attempt(&key, Limit::per_minute(10)).await??;

    let (at, referee) = open(&token).await?;
    let code = match links::issue_otp(&at).await? {
        OtpIssue::Issued(code) => code,
        OtpIssue::TooSoon => {
            return Err(laravel::abort_with(
                429,
                "Please wait a moment before requesting another code.",
            ));
        }
        OtpIssue::TooMany => {
            return Err(laravel::abort_with(
                429,
                "Too many code requests. Please try again later.",
            ));
        }
    };

    let email = references::referee_email(&referee).await?;
    let page = references::page(referee).await?;
    mail::send(mail::otp(&email, &code, &OrgSender::of(&page.org))).await?;

    inertia::flash("toast", "Check your email for a six-digit verification code.")?;
    Ok(Redirect::back())
}

#[laravel::input]
#[validate(anyone)]
pub struct VerifyCode {
    #[validate(required, max_length(12))]
    pub code: String,
}

pub async fn verify(Params(token): Params<String>, Valid(form): Valid<VerifyCode>) -> laravel::Result<Redirect> {
    let key = format!("otp:verify:{}", RequestMeta::current().ip_or_marker());
    rate_limit::attempt(&key, Limit::per_minute(15)).await??;

    let (at, referee) = open(&token).await?;
    match links::verify_otp(&at, &form.code).await? {
        OtpCheck::Verified => {}
        OtpCheck::Wrong => laravel::validation::invalid!(code => "That code is not correct."),
        OtpCheck::Expired => laravel::validation::invalid!(code => "The code has expired. Request a new one."),
        OtpCheck::Exhausted => laravel::validation::invalid!(code => "Too many attempts. Request a new code."),
    }

    references::mark_verified(&referee).await?;
    Ok(Redirect::to(format!("/ref/{token}/respond")).with_cookie(links::referee_session_cookie(at.id)))
}

/// The verified link this browser holds, or a redirect back to verification.
async fn verified(token: &str, request: &Request) -> laravel::Result<Result<(AccessToken, Referee), Redirect>> {
    let back = || Ok(Err(Redirect::to(format!("/ref/{token}"))));
    let Some((at, referee)) = find(token).await? else {
        return back();
    };
    let session = links::read_session(request.cookie(links::REFEREE_SESSION_COOKIE).as_deref());
    if session != Some(at.id) || at.verified_at.is_none() || links::check_open(&at).is_err() {
        return back();
    }
    Ok(Ok((at, referee)))
}

pub async fn respond(Params(token): Params<String>, request: Request) -> laravel::Result<Response> {
    let referee = match verified(&token, &request).await? {
        Ok((_, referee)) => referee,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let RefereePage {
        referee,
        candidate,
        role_title,
        org,
    } = references::page(referee).await?;

    Ok(inertia::render(
        "references/Respond",
        props! {
            token => token, orgName => org.name, roleTitle => role_title, candidateName => candidate,
            relationship => referee.relationship, retentionDays => org.retention_days,
            questions => json!(referee.questions.0),
        },
    )
    .into_response())
}

#[laravel::input]
#[validate(anyone)]
pub struct Answers {
    #[serde(default)]
    pub answers: HashMap<String, String>,
}

pub async fn submit(
    Params(token): Params<String>,
    form: laravel::validation::ValidRequest<Answers>,
) -> laravel::Result<Response> {
    let (form, request) = form.into_parts();
    let (at, referee) = match verified(&token, &request).await? {
        Ok(found) => found,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    references::submit(&referee, &at, &form.answers).await?;

    Ok(Redirect::to("/ref/done?outcome=responded")
        .without_cookie(links::REFEREE_SESSION_COOKIE)
        .into_response())
}

/// Declining needs the same verification, so only the referee can close the request.
pub async fn decline(Params(token): Params<String>, request: Request) -> laravel::Result<Response> {
    let (at, referee) = match verified(&token, &request).await? {
        Ok(found) => found,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    references::decline(&referee, &at).await?;

    Ok(Redirect::to("/ref/done?outcome=declined")
        .without_cookie(links::REFEREE_SESSION_COOKIE)
        .into_response())
}

#[laravel::query]
pub struct DoneQuery {
    pub outcome: Option<String>,
}

pub async fn done(Query(query): Query<DoneQuery>) -> Page {
    let outcome = match query.outcome.as_deref() {
        Some("declined") => "declined",
        _ => "responded",
    };
    inertia::render("references/Done", props! { outcome => outcome })
}
