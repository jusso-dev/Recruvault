//! Resend's Svix-signed webhook. Bounces and complaints update suppression in one transaction
//! before the 200, so a failed write makes Resend retry.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use laravel::prelude::*;
use serde::Deserialize;
use serde_json::json;
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::mail;

/// Fails closed: without a secret the signature can't be checked, and unsigned payloads would
/// mutate suppression. Timestamps more than five minutes off are rejected.
pub fn verify_svix(
    secret: Option<&str>,
    id: Option<&str>,
    timestamp: Option<&str>,
    signature: Option<&str>,
    payload: &[u8],
    now: i64,
) -> bool {
    let (Some(secret), Some(id), Some(timestamp), Some(signature)) =
        (secret.filter(|s| !s.is_empty()), id, timestamp, signature)
    else {
        return false;
    };
    if timestamp.parse::<i64>().map_or(true, |at| (now - at).abs() > 300) {
        return false;
    }
    let Ok(key) = STANDARD.decode(secret.trim_start_matches("whsec_")) else {
        return false;
    };

    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&key).expect("any key length");
    mac.update(format!("{id}.{timestamp}.").as_bytes());
    mac.update(payload);
    let expected = STANDARD.encode(mac.finalize().into_bytes());

    signature
        .split(' ')
        .filter_map(|part| part.split_once(',').map(|(_, sig)| sig))
        .any(|sig| sig.len() == expected.len() && bool::from(sig.as_bytes().ct_eq(expected.as_bytes())))
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    data: Option<EventData>,
}

#[derive(Deserialize)]
struct EventData {
    to: Option<serde_json::Value>,
    email_id: Option<String>,
}

pub async fn resend(request: Request) -> laravel::Result<Response> {
    let payload = request.content().map(|bytes| bytes.to_vec()).unwrap_or_default();
    let secret = std::env::var("RESEND_WEBHOOK_SECRET").ok();
    let now = laravel::now().timestamp().as_second();
    let verified = verify_svix(
        secret.as_deref(),
        request.header("svix-id"),
        request.header("svix-timestamp"),
        request.header("svix-signature"),
        &payload,
        now,
    );
    if !verified {
        return Ok((StatusCode::UNAUTHORIZED, Json(json!({ "error": "invalid signature" }))).into_response());
    }

    let event: Event = serde_json::from_slice(&payload).map_err(|_| laravel::abort_with(400, "Invalid payload."))?;
    let data = event.data.unwrap_or(EventData {
        to: None,
        email_id: None,
    });
    let to = match data.to {
        Some(serde_json::Value::Array(list)) => list.first().and_then(|v| v.as_str()).map(str::to_owned),
        Some(serde_json::Value::String(to)) => Some(to),
        _ => None,
    };
    if let Some(to) = to {
        mail::apply_email_event(&event.kind, &to, data.email_id.as_deref()).await?;
    }

    Ok(Json(json!({ "ok": true })).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_svix_signatures() {
        let secret = format!("whsec_{}", STANDARD.encode(b"secret-key-bytes"));
        let (id, ts, body) = ("msg_1", "1700000000", br#"{"type":"email.bounced"}"#);
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(b"secret-key-bytes").unwrap();
        mac.update(format!("{id}.{ts}.").as_bytes());
        mac.update(body);
        let sig = format!("v1,{}", STANDARD.encode(mac.finalize().into_bytes()));

        assert!(verify_svix(
            Some(&secret),
            Some(id),
            Some(ts),
            Some(&sig),
            body,
            1_700_000_100
        ));
        assert!(!verify_svix(
            Some(&secret),
            Some(id),
            Some(ts),
            Some(&sig),
            body,
            1_700_001_000
        ));
        assert!(!verify_svix(None, Some(id), Some(ts), Some(&sig), body, 1_700_000_100));
        assert!(!verify_svix(
            Some(&secret),
            Some(id),
            Some(ts),
            Some("v1,forged"),
            body,
            1_700_000_100
        ));
    }

    #[test]
    fn accepts_secret_without_whsec_prefix() {
        let secret = STANDARD.encode(b"secret-key-bytes");
        let (id, ts, body) = ("msg_1", "1700000000", br#"{"type":"email.bounced"}"#);
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(b"secret-key-bytes").unwrap();
        mac.update(format!("{id}.{ts}.").as_bytes());
        mac.update(body);
        let sig = format!("v1,{}", STANDARD.encode(mac.finalize().into_bytes()));

        assert!(verify_svix(
            Some(&secret),
            Some(id),
            Some(ts),
            Some(&sig),
            body,
            1_700_000_100
        ));
    }
}
