use laravel::context;
use laravel::http::{Next, middleware};
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::config::recruvault::Recruvault;

/// Audit and rate-limit metadata for the current request.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RequestMeta {
    pub ip: Option<String>,
    pub user_agent: Option<String>,
}

const KEY: &str = "request.meta";

impl RequestMeta {
    pub fn current() -> Self {
        context::get_hidden(KEY).unwrap_or_default()
    }

    /// The rate-limit key part: the client address, or a stable marker when there isn't one.
    pub fn ip_or_marker(&self) -> String {
        self.ip.clone().unwrap_or_else(|| "unknown".into())
    }
}

/// `x-forwarded-for` is client-controlled except for the entries our own proxies append, so the
/// entry `TRUSTED_PROXY_HOPS` from the end is the client. With 0 hops the header is ignored.
pub fn client_ip(forwarded_for: Option<&str>, hops: u8) -> Option<String> {
    if hops == 0 {
        return None;
    }
    let chain: Vec<&str> = forwarded_for
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .collect();

    chain
        .len()
        .checked_sub(hops as usize)
        .map(|index| chain[index].to_owned())
}

#[middleware]
pub async fn capture_request_meta(request: Request, next: Next) -> Response {
    let hops = laravel::config().section::<Recruvault>().trusted_proxy_hops;
    let meta = RequestMeta {
        ip: client_ip(request.header("x-forwarded-for"), hops),
        user_agent: request.header("user-agent").map(str::to_owned),
    };
    context::add_hidden(KEY, meta);

    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::client_ip;

    #[test]
    fn reads_the_entry_our_proxies_appended() {
        assert_eq!(client_ip(Some("1.1.1.1, 2.2.2.2"), 1).as_deref(), Some("2.2.2.2"));
        assert_eq!(client_ip(Some("1.1.1.1, 2.2.2.2"), 2).as_deref(), Some("1.1.1.1"));
        assert_eq!(client_ip(Some("1.1.1.1"), 2), None);
        assert_eq!(client_ip(Some("1.1.1.1"), 0), None);
        assert_eq!(client_ip(None, 1), None);
    }
}

/// CSRF for `/api/v1`. Only a call riding a signed-in browser session can be forged, so it alone
/// must pass the same check as a web form; a bearer-key or guest call carries no ambient
/// credential and goes on to be authenticated (or refused with 401) as usual.
#[middleware]
pub async fn api_csrf(request: Request, next: Next) -> Response {
    let signed_in = matches!(request.user::<crate::models::User>().await, Ok(Some(_)));
    if request.header("authorization").is_some() || !signed_in {
        return next.run(request).await;
    }
    match laravel::http::middleware::PreventRequestForgery::new()
        .handle(request, next)
        .await
    {
        Ok(response) => response,
        Err(error) => crate::api::error_response(error),
    }
}
