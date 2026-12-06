//! Link and invitation tokens. Each is an HMAC of its row ID under the server's link secret, so
//! the row (holding only the hash) commits with its delivery job, and the worker rebuilds the
//! same link on every retry without the raw token being stored, logged, or queued.

use hmac::{Hmac, KeyInit, Mac};
use laravel::str::Uuid;
use sha2::Sha256;

use crate::config::recruvault::Recruvault;
use crate::crypto::keys::sha256_hex;
use crate::crypto::vault::b64url;

fn token(purpose: &str, id: Uuid) -> (String, String) {
    let config = Recruvault::current();
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(config.link_secret().as_bytes())
        .expect("HMAC accepts any key length");
    mac.update(format!("{purpose}:v1:{id}").as_bytes());
    let token = b64url(&mac.finalize().into_bytes());
    let hash = sha256_hex(&token);

    (token, hash)
}

pub fn delivery_link_token(access_token_id: Uuid) -> (String, String) {
    token("request-link", access_token_id)
}

pub fn invitation_link_token(invitation_id: Uuid) -> (String, String) {
    token("org-invite", invitation_id)
}

pub fn referee_link_token(access_token_id: Uuid) -> (String, String) {
    token("referee-link", access_token_id)
}

pub fn timesheet_approval_token(approval_id: Uuid) -> (String, String) {
    token("timesheet-approval", approval_id)
}

pub fn app_url(path: &str) -> String {
    format!("{}{path}", laravel::config().app.url.trim_end_matches('/'))
}
