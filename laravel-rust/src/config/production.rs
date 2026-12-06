//! Production safety checks, ported from the TypeScript `env.ts`. A production boot with any of
//! these problems stops before serving, and `env:check` reports them, naming variables only and
//! never printing a value.

use std::collections::HashSet;

/// Reads one variable, empty treated as unset.
pub type Lookup<'a> = &'a dyn Fn(&str) -> Option<String>;

fn low_entropy(value: &str) -> bool {
    let lower = value.to_lowercase();
    if ["placeholder", "changeme", "example", "test-"]
        .iter()
        .any(|p| lower.contains(p))
    {
        return true;
    }
    lower.chars().collect::<HashSet<_>>().len() < 10
}

const DEFAULT_PASSWORDS: [&str; 5] = ["recruvault", "recruvault-secret", "password", "postgres", "changeme"];

/// Every problem with a production environment, as `(variable, message)`.
pub fn problems(get: Lookup<'_>) -> Vec<(&'static str, &'static str)> {
    let mut found = Vec::new();
    let mut fail = |name, message| found.push((name, message));
    let is_true = |name: &str| get(name).as_deref() == Some("true");

    match get("BETTER_AUTH_SECRET") {
        Some(secret) if secret.len() >= 32 => {}
        _ => fail(
            "BETTER_AUTH_SECRET",
            "BETTER_AUTH_SECRET must be at least 32 characters.",
        ),
    }
    if !get("LOCAL_KEK").is_some_and(|k| k.len() == 64 && k.chars().all(|c| c.is_ascii_hexdigit())) {
        fail("LOCAL_KEK", "LOCAL_KEK must be 32 bytes of hex (openssl rand -hex 32).");
    }
    if get("APP_KEY").is_none() {
        fail(
            "APP_KEY",
            "APP_KEY is required. Generate one with `key:generate --show`.",
        );
    }
    if is_true("APP_DEBUG") {
        fail("APP_DEBUG", "APP_DEBUG must be false in production.");
    }
    if is_true("SCAN_DISABLED") {
        fail("SCAN_DISABLED", "SCAN_DISABLED must not be true in production.");
    }
    if get("PLAYWRIGHT_TEST").as_deref() == Some("1") {
        fail("PLAYWRIGHT_TEST", "PLAYWRIGHT_TEST must not be enabled in production.");
    }
    if get("BOOTSTRAP_TOKEN").is_some_and(|t| t.len() < 32) {
        fail(
            "BOOTSTRAP_TOKEN",
            "BOOTSTRAP_TOKEN must be at least 32 characters in production.",
        );
    }
    if get("RESEND_API_KEY").is_none() {
        fail("RESEND_API_KEY", "RESEND_API_KEY is required in production.");
    }
    if get("MAIL_MAILER").as_deref() != Some("resend") {
        fail(
            "MAIL_MAILER",
            "MAIL_MAILER must be resend in production; verification and invitation mail is required.",
        );
    }
    if !get("MAIL_FROM_ADDRESS").is_some_and(|a| a.contains('@') && !a.ends_with("@example.com")) {
        fail(
            "MAIL_FROM_ADDRESS",
            "MAIL_FROM_ADDRESS must be a real sending address in production.",
        );
    }
    if !get("APP_URL").is_some_and(|url| url.starts_with("https://")) {
        fail("APP_URL", "APP_URL must use https in production.");
    }
    if !get("SESSION_ENCRYPT").is_some_and(|v| v == "true") {
        fail(
            "SESSION_ENCRYPT",
            "SESSION_ENCRYPT must be true: session rows hold secure-link URLs.",
        );
    }
    if get("S3_BUCKET").is_none() {
        fail("S3_BUCKET", "S3_BUCKET is required.");
    }

    let secrets: Vec<(&'static str, String)> = ["BETTER_AUTH_SECRET", "LOCAL_KEK", "BOOTSTRAP_TOKEN"]
        .into_iter()
        .filter_map(|name| get(name).map(|value| (name, value)))
        .collect();
    for (name, value) in &secrets {
        if low_entropy(value) {
            fail(
                name,
                "This value looks like a placeholder. Generate it with openssl rand -hex 32.",
            );
        }
    }
    let distinct: HashSet<&String> = secrets.iter().map(|(_, v)| v).collect();
    if distinct.len() != secrets.len() {
        fail(
            "BETTER_AUTH_SECRET",
            "BETTER_AUTH_SECRET, LOCAL_KEK, and BOOTSTRAP_TOKEN must be different values.",
        );
    }

    if get("AWS_ACCESS_KEY_ID").is_some_and(|v| DEFAULT_PASSWORDS.contains(&v.as_str())) {
        fail(
            "AWS_ACCESS_KEY_ID",
            "Refusing a default object-storage access key in production.",
        );
    }
    if get("AWS_SECRET_ACCESS_KEY").is_some_and(|v| DEFAULT_PASSWORDS.contains(&v.as_str())) {
        fail(
            "AWS_SECRET_ACCESS_KEY",
            "Refusing a default object-storage secret in production.",
        );
    }
    if get("DATABASE_URL").is_some_and(|url| url.contains("//recruvault:recruvault@") || url.contains(":password@")) {
        fail("DATABASE_URL", "Refusing a default database password in production.");
    }
    found
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::problems;

    fn check(pairs: &[(&str, &str)]) -> Vec<&'static str> {
        let env: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        problems(&|name| env.get(name).cloned().filter(|v| !v.is_empty()))
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    const GOOD: [(&str, &str); 11] = [
        ("BETTER_AUTH_SECRET", "9f2c7a41e8d3b605f1a2c4e7d9b3a6f8"),
        (
            "LOCAL_KEK",
            "3a7f19c4e2b8d6051f9a3c7e2d4b6a8f0c1e3d5b7a9f2c4e6d8b0a1c3e5f7d9b",
        ),
        ("APP_KEY", "base64:abc"),
        ("APP_DEBUG", "false"),
        ("RESEND_API_KEY", "re_x"),
        ("MAIL_MAILER", "resend"),
        ("MAIL_FROM_ADDRESS", "no-reply@mail.recruvault.com.au"),
        ("APP_URL", "https://recruvault.example.com"),
        ("S3_BUCKET", "documents"),
        ("DATABASE_URL", "postgres://app:Xy7q@db/app"),
        ("SESSION_ENCRYPT", "true"),
    ];

    #[test]
    fn a_complete_environment_passes() {
        assert!(check(&GOOD).is_empty());
    }

    #[test]
    fn unsafe_values_are_named() {
        let mut env = GOOD.to_vec();
        env.extend([
            ("SCAN_DISABLED", "true"),
            ("APP_URL", "http://localhost"),
            ("AWS_SECRET_ACCESS_KEY", "recruvault-secret"),
            ("BOOTSTRAP_TOKEN", "short"),
        ]);
        let named = check(&env);
        for name in ["SCAN_DISABLED", "APP_URL", "AWS_SECRET_ACCESS_KEY", "BOOTSTRAP_TOKEN"] {
            assert!(named.contains(&name), "{name} not reported");
        }
        assert!(check(&[("LOCAL_KEK", "0".repeat(64).leak())]).contains(&"LOCAL_KEK"));
    }

    #[test]
    fn shared_secrets_are_refused() {
        let mut env = GOOD.to_vec();
        env.push(("BOOTSTRAP_TOKEN", GOOD[0].1));
        assert!(check(&env).contains(&"BETTER_AUTH_SECRET"));
    }
}

/// The variables the production check reads. Values stay in memory; only names are reported.
#[derive(Clone, laravel::config::Section)]
pub struct ProductionEnv {
    #[env("APP_ENV")]
    app_env: Option<String>,
    #[env("APP_KEY")]
    app_key: Option<String>,
    #[env("APP_DEBUG")]
    app_debug: Option<String>,
    #[env("APP_URL")]
    app_url: Option<String>,
    #[env("DATABASE_URL")]
    database_url: Option<String>,
    #[env("BETTER_AUTH_SECRET")]
    better_auth_secret: Option<String>,
    #[env("LOCAL_KEK")]
    local_kek: Option<String>,
    #[env("BOOTSTRAP_TOKEN")]
    bootstrap_token: Option<String>,
    #[env("SCAN_DISABLED")]
    scan_disabled: Option<String>,
    #[env("PLAYWRIGHT_TEST")]
    playwright_test: Option<String>,
    #[env("RESEND_API_KEY")]
    resend_api_key: Option<String>,
    #[env("MAIL_MAILER")]
    mail_mailer: Option<String>,
    #[env("MAIL_FROM_ADDRESS")]
    mail_from_address: Option<String>,
    #[env("S3_BUCKET")]
    s3_bucket: Option<String>,
    #[env("SESSION_ENCRYPT")]
    session_encrypt: Option<String>,
    #[env("AWS_ACCESS_KEY_ID")]
    aws_access_key_id: Option<String>,
    #[env("AWS_SECRET_ACCESS_KEY")]
    aws_secret_access_key: Option<String>,
}

impl ProductionEnv {
    pub fn current() -> Self {
        laravel::config().section::<Self>().clone()
    }

    fn get(&self, name: &str) -> Option<String> {
        let value = match name {
            "APP_ENV" => &self.app_env,
            "APP_KEY" => &self.app_key,
            "APP_DEBUG" => &self.app_debug,
            "APP_URL" => &self.app_url,
            "DATABASE_URL" => &self.database_url,
            "BETTER_AUTH_SECRET" => &self.better_auth_secret,
            "LOCAL_KEK" => &self.local_kek,
            "BOOTSTRAP_TOKEN" => &self.bootstrap_token,
            "SCAN_DISABLED" => &self.scan_disabled,
            "PLAYWRIGHT_TEST" => &self.playwright_test,
            "RESEND_API_KEY" => &self.resend_api_key,
            "MAIL_MAILER" => &self.mail_mailer,
            "MAIL_FROM_ADDRESS" => &self.mail_from_address,
            "S3_BUCKET" => &self.s3_bucket,
            "SESSION_ENCRYPT" => &self.session_encrypt,
            "AWS_ACCESS_KEY_ID" => &self.aws_access_key_id,
            "AWS_SECRET_ACCESS_KEY" => &self.aws_secret_access_key,
            _ => return None,
        };
        value.clone().filter(|v| !v.is_empty())
    }

    pub fn is_production(&self) -> bool {
        self.get("APP_ENV").as_deref() == Some("production")
    }

    pub fn problems(&self) -> Vec<(&'static str, &'static str)> {
        problems(&|name| self.get(name))
    }
}
