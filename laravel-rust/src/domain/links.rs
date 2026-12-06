//! Secure request links. A recipient opens an opaque, expiring link, proves they hold the address
//! it was sent to with a one-time code, and then submits: consent, answers sealed to the
//! organisation, and scanned, encrypted uploads. Drafts are wrapped with a per-link secret only
//! this browser holds.

use hmac::{Hmac, KeyInit, Mac};
use laravel::cookie::{Cookie, SameSite};
use laravel::db;
use laravel::str::Uuid;
use laravel::time::{SignedDuration, Timestamp};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::config::recruvault::Recruvault;
use crate::crypto::keys::{constant_time_eq_hex, generate_otp, sha256_hex};
use crate::crypto::vault::{b64url, random_bytes};
use crate::models::{AccessToken, TokenPurpose};

pub const SESSION_COOKIE: &str = "rv_link_session";
pub const REFEREE_SESSION_COOKIE: &str = "rv_referee_session";
const DRAFT_COOKIE_PREFIX: &str = "rv_link_draft_";
const SESSION_TTL: SignedDuration = SignedDuration::from_hours(1);

pub const OTP_TTL: SignedDuration = SignedDuration::from_mins(10);
pub const OTP_MAX_ATTEMPTS: i32 = 5;
/// A fresh code resets the per-code attempt counter, so issuance is bounded too: five codes per
/// hour, at least 30 seconds apart. That caps total guesses at about 25 against 10^6.
const OTP_RESEND_WINDOW: SignedDuration = SignedDuration::from_hours(1);
const OTP_MAX_RESENDS: i32 = 5;
const OTP_MIN_INTERVAL: SignedDuration = SignedDuration::from_secs(30);

fn now() -> Timestamp {
    laravel::now().into()
}

fn secure() -> bool {
    laravel::config().app.env.is_production()
}

/// Why a link can't be used, in the words the responder sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    Invalid,
    Expired,
    Revoked,
    Completed,
}

impl Closed {
    pub fn message(self) -> &'static str {
        match self {
            Closed::Invalid => "This link is not valid.",
            Closed::Expired => "This link has expired.",
            Closed::Revoked => "This link has been revoked by the sender.",
            Closed::Completed => "This request has already been completed.",
        }
    }
}

pub fn check_open(token: &AccessToken) -> Result<(), Closed> {
    if token.expires_at < now() {
        return Err(Closed::Expired);
    }
    if token.revoked_at.is_some() {
        return Err(Closed::Revoked);
    }
    if token.consumed_at.is_some() {
        return Err(Closed::Completed);
    }
    Ok(())
}

pub async fn find_by_raw(raw: &str) -> laravel::Result<Option<AccessToken>> {
    find_with_purpose(raw, TokenPurpose::RequestLink).await
}

/// Each purpose has its own routes, so a token never opens another purpose's flow.
pub async fn find_with_purpose(raw: &str, purpose: TokenPurpose) -> laravel::Result<Option<AccessToken>> {
    AccessToken::query()
        .filter(AccessToken::token_hash.eq(sha256_hex(raw)) & AccessToken::purpose.eq(purpose))
        .first()
        .await
}

// --- One-time codes -----------------------------------------------------------------------

pub enum OtpIssue {
    Issued(String),
    TooSoon,
    TooMany,
}

/// Issues a fresh code within the resend limits, storing only its hash.
pub async fn issue_otp(token: &AccessToken) -> laravel::Result<OtpIssue> {
    let at = now();
    if token
        .otp_last_sent_at
        .is_some_and(|last| at.duration_since(last) < OTP_MIN_INTERVAL)
    {
        return Ok(OtpIssue::TooSoon);
    }
    let window_active = token
        .otp_window_start
        .is_some_and(|start| at.duration_since(start) < OTP_RESEND_WINDOW);
    let resends = if window_active { token.otp_resends } else { 0 };
    if resends >= OTP_MAX_RESENDS {
        return Ok(OtpIssue::TooMany);
    }

    let (code, hash) = generate_otp();
    let (id, expires, count) = (token.id, at.checked_add(OTP_TTL).unwrap_or(at), resends + 1);
    let window_start = if window_active {
        token.otp_window_start
    } else {
        Some(at)
    };
    db::query!(
        "UPDATE access_tokens SET otp_hash = {hash}, otp_expires_at = {expires}, otp_attempts = 0, otp_resends = {count},
           otp_window_start = {window_start}, otp_last_sent_at = {at} WHERE id = {id}"
    )
    .update()
    .await?;

    Ok(OtpIssue::Issued(code))
}

pub enum OtpCheck {
    Verified,
    Wrong,
    Expired,
    Exhausted,
}

pub async fn verify_otp(token: &AccessToken, code: &str) -> laravel::Result<OtpCheck> {
    let (Some(stored), Some(expires)) = (&token.otp_hash, token.otp_expires_at) else {
        return Ok(OtpCheck::Expired);
    };
    if expires < now() {
        return Ok(OtpCheck::Expired);
    }
    if token.otp_attempts >= OTP_MAX_ATTEMPTS {
        return Ok(OtpCheck::Exhausted);
    }

    let id = token.id;
    if !constant_time_eq_hex(&sha256_hex(code.trim()), stored) {
        db::query!("UPDATE access_tokens SET otp_attempts = otp_attempts + 1 WHERE id = {id}")
            .update()
            .await?;
        return Ok(OtpCheck::Wrong);
    }

    let at = now();
    db::query!("UPDATE access_tokens SET verified_at = {at}, otp_hash = NULL WHERE id = {id}")
        .update()
        .await?;
    Ok(OtpCheck::Verified)
}

// --- Link sessions ------------------------------------------------------------------------

fn sign(payload: &str) -> String {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(Recruvault::current().link_secret().as_bytes())
        .expect("any key length");
    mac.update(payload.as_bytes());
    b64url(&mac.finalize().into_bytes())
}

/// A short-lived signed cookie scoped to one access token: it authorises the rest of the link
/// flow without an account. Same `id.expiresMs.sig` format as the TypeScript app.
pub fn session_cookie(access_token_id: Uuid) -> Cookie {
    signed_session(SESSION_COOKIE, access_token_id)
}

/// The referee's session, under its own name so it never authorises the request-link flow.
pub fn referee_session_cookie(access_token_id: Uuid) -> Cookie {
    signed_session(REFEREE_SESSION_COOKIE, access_token_id)
}

fn signed_session(name: &'static str, access_token_id: Uuid) -> Cookie {
    let expires = laravel::now().timestamp().as_millisecond() + SESSION_TTL.as_millis() as i64;
    let payload = format!("{access_token_id}.{expires}");
    let value = format!("{payload}.{}", sign(&payload));

    Cookie::new(name, value)
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(secure())
        .path("/")
        .max_age(SESSION_TTL)
}

pub fn read_session(cookie: Option<&str>) -> Option<Uuid> {
    let mut parts = cookie?.split('.');
    let (id, expires, signature) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }

    let expected = sign(&format!("{id}.{expires}"));
    let signatures_match = bool::from(Sha256::digest(signature.as_bytes()).ct_eq(&Sha256::digest(expected.as_bytes())));
    let unexpired = expires
        .parse::<i64>()
        .is_ok_and(|ms| ms >= laravel::now().timestamp().as_millisecond());

    (signatures_match && unexpired).then(|| id.parse().ok()).flatten()
}

pub fn draft_cookie_name(access_token_id: Uuid) -> String {
    format!("{DRAFT_COOKIE_PREFIX}{access_token_id}")
}

/// A random per-link secret wrapping saved drafts, held only in this browser. It lives as long as
/// the link, independent of the one-hour session, and is scoped to `/r/` because an expiry
/// reminder rotates the token path. An existing secret is never replaced, or the draft is lost.
pub fn draft_cookie(access_token_id: Uuid, link_expires_at: Timestamp) -> Option<Cookie> {
    let remaining = link_expires_at.duration_since(now()).as_secs();
    (remaining > 0).then(|| {
        Cookie::new(draft_cookie_name(access_token_id), b64url(&random_bytes::<32>()))
            .http_only(true)
            .same_site(SameSite::Lax)
            .secure(secure())
            .path("/r/")
            .max_age(SignedDuration::from_secs(remaining))
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn otp_limits_bound_guessing() {
        const { assert!(super::OTP_MAX_RESENDS * super::OTP_MAX_ATTEMPTS <= 25) };
    }
}
