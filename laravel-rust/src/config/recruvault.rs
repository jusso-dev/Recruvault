use laravel::config::Section;

/// Settings shared with the TypeScript deployment, read from the same environment variables so
/// an existing install's `.env` keeps working.
#[derive(Clone, Section)]
pub struct Recruvault {
    /// Signs link and invitation tokens. Falls back to the auth secret, as the TypeScript app did.
    #[env("BETTER_AUTH_SECRET", required)]
    pub auth_secret: String,

    #[env("LINK_SESSION_SECRET")]
    pub link_session_secret: Option<String>,

    /// Deployment key that wraps legacy data keys and render delegations: 32 bytes of hex.
    #[env("LOCAL_KEK", required)]
    pub local_kek: String,

    #[env("ALLOW_RECRUITER_SIGNUP", default = false)]
    pub allow_recruiter_signup: bool,

    #[env("BOOTSTRAP_TOKEN")]
    pub bootstrap_token: Option<String>,

    #[env("BOOTSTRAP_RECOVERY_TOKEN")]
    pub bootstrap_recovery_token: Option<String>,

    #[env("API_CORS_ORIGINS", separator = ",")]
    pub api_cors_origins: Vec<String>,

    #[env("TRUSTED_PROXY_HOPS", default = 1)]
    pub trusted_proxy_hops: u8,

    #[env("SHARED_SENDING_DOMAIN", default = "mail.recruvault.example")]
    pub shared_sending_domain: String,

    #[env("SMS_ENABLED", default = false)]
    pub sms_enabled: bool,

    #[env("SCAN_DISABLED", default = false)]
    pub scan_disabled: bool,

    #[env("CLAMAV_HOST", default = "localhost")]
    pub clamav_host: String,

    #[env("CLAMAV_PORT", default = 3310)]
    pub clamav_port: u16,
}

impl Recruvault {
    pub fn current() -> Self {
        laravel::config().section::<Self>().clone()
    }

    pub fn link_secret(&self) -> &str {
        self.link_session_secret.as_deref().unwrap_or(&self.auth_secret)
    }
}
