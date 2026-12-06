//! Resend's Domains API for custom sending domains (SPF and DKIM). DNS records are shown to the
//! organisation admin, and verification marks the organisation's domain verified.

use laravel::http::client;
use serde::{Deserialize, Serialize};

const API: &str = "https://api.resend.com/domains";

fn key() -> Option<String> {
    std::env::var("RESEND_API_KEY").ok().filter(|key| !key.is_empty())
}

pub fn enabled() -> bool {
    key().is_some()
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DnsRecord {
    pub record: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub value: String,
    #[serde(default)]
    pub ttl: Option<String>,
    pub status: String,
}

#[derive(Deserialize)]
struct Domain {
    id: String,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    records: Vec<DnsRecord>,
}

fn required_key() -> laravel::Result<String> {
    key().ok_or_else(|| laravel::Error::msg("RESEND_API_KEY is required to manage sending domains."))
}

pub async fn create(name: &str) -> laravel::Result<String> {
    let domain: Domain = client::post(API)
        .token(&required_key()?)
        .json(serde_json::json!({ "name": name }))
        .await?
        .json()?;
    Ok(domain.id)
}

pub async fn records(id: &str) -> laravel::Result<(String, Vec<DnsRecord>)> {
    let domain: Domain = client::get(format!("{API}/{id}"))
        .token(&required_key()?)
        .await?
        .json()?;
    Ok((domain.status.unwrap_or_default(), domain.records))
}

/// Asks Resend to re-check DNS, then reports whether the domain is verified.
pub async fn verify(id: &str) -> laravel::Result<bool> {
    client::post(format!("{API}/{id}/verify"))
        .token(&required_key()?)
        .await?;
    Ok(records(id).await?.0 == "verified")
}

/// Best-effort cleanup.
pub async fn remove(id: &str) {
    if let Ok(key) = required_key() {
        let _ = client::delete(format!("{API}/{id}")).token(&key).await;
    }
}
