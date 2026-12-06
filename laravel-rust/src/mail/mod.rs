//! Transactional email. Email is part of the security surface: one plain, accessible template,
//! links only to the Recruvault domain, and OTP mail says plainly that Recruvault never asks for
//! the code. Every HTML email carries a text alternative, and hard-bounced addresses are skipped.

pub mod references;
pub mod resend_domains;
pub mod timesheets;

use laravel::db;
use laravel::mail::{self, Address, Mailable, Message};
use laravel::time::Timestamp;
use serde::Serialize;

use crate::config::recruvault::Recruvault;

const DEFAULT_FOOTER: &str = "Recruvault will never ask for your password or verification code by email. Links in Recruvault emails only ever point to your Recruvault domain.";
const DEFAULT_TEXT_FOOTER: &str = "Recruvault will never ask for your password or verification code by email.";

/// The sending identity for an organisation's email.
#[derive(Clone, Debug, Default, Serialize)]
pub struct OrgSender {
    pub org_name: String,
    pub sender_name: Option<String>,
    pub custom_domain: Option<String>,
}

impl OrgSender {
    pub fn of(org: &crate::models::Organisation) -> Self {
        let custom_domain = matches!(org.sending_mode, crate::models::SendingMode::CustomDomain)
            .then(|| {
                org.sending_domain
                    .clone()
                    .filter(|_| org.sending_domain_verified_at.is_some())
            })
            .flatten();
        let sender_name = org
            .branding
            .get("senderName")
            .and_then(|v| v.as_str())
            .map(str::to_owned);

        Self {
            org_name: org.name.clone(),
            sender_name,
            custom_domain,
        }
    }
}

/// A verified custom domain when configured, otherwise the shared domain with the org's name.
pub fn from_address(org: Option<&OrgSender>) -> Address {
    let display = |org: &OrgSender| org.sender_name.clone().unwrap_or_else(|| org.org_name.clone());

    if let Some(org) = org
        && let Some(domain) = &org.custom_domain
    {
        return Address::new(format!("no-reply@{domain}")).with_name(display(org));
    }

    let config = &laravel::config().mail;
    let name = match org {
        Some(org) => format!("{} via Recruvault", display(org)),
        None => "Recruvault".to_owned(),
    };

    Address::new(config.from.email()).with_name(name)
}

/// One email in Recruvault's house style. Fields mirror the TypeScript `EmailContent`.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Email {
    pub to: String,
    #[serde(skip)]
    pub from: Option<Address>,
    pub subject: String,
    /// Trusted HTML. Escape any user-provided value with [`escape`] before interpolating it.
    pub heading: String,
    pub body: String,
    pub cta_label: Option<String>,
    pub cta_url: Option<String>,
    pub footer_note: Option<String>,
    pub code: Option<String>,
}

impl Email {
    pub fn html(&self) -> String {
        let code = self.code.as_ref().map(|code| format!(
            r#"<p style="font-size:28px;letter-spacing:6px;font-weight:700;text-align:center;background:#f4f4f5;border-radius:8px;padding:16px;margin:0 0 20px;">{code}</p>"#
        )).unwrap_or_default();
        let cta = match (&self.cta_label, &self.cta_url) {
            (Some(label), Some(url)) => format!(
                r#"<p style="margin:0 0 20px;"><a href="{}" style="display:inline-block;background:#18181b;color:#ffffff;text-decoration:none;padding:12px 20px;border-radius:8px;font-size:15px;font-weight:600;">{label}</a></p>"#,
                escape(url)
            ),
            _ => String::new(),
        };
        let footer = self.footer_note.as_deref().unwrap_or(DEFAULT_FOOTER);

        format!(
            r#"<!doctype html>
<html lang="en">
<body style="margin:0;padding:24px;background:#f4f4f5;font-family:ui-sans-serif,system-ui,-apple-system,sans-serif;color:#18181b;">
  <div style="max-width:520px;margin:0 auto;background:#ffffff;border-radius:12px;padding:32px;border:1px solid #e4e4e7;">
    <h1 style="font-size:20px;margin:0 0 16px;">{heading}</h1>
    <p style="font-size:15px;line-height:1.6;margin:0 0 20px;">{body}</p>
    {code}
    {cta}
    <p style="font-size:13px;color:#52525b;line-height:1.5;margin:20px 0 0;border-top:1px solid #e4e4e7;padding-top:16px;">
      {footer}
    </p>
  </div>
</body>
</html>"#,
            heading = self.heading,
            body = self.body,
        )
    }

    pub fn text(&self) -> String {
        let mut parts = vec![strip_tags(&self.heading), String::new(), strip_tags(&self.body)];
        if let Some(code) = &self.code {
            parts.push(format!("\nYour code: {code}"));
        }
        if let (Some(label), Some(url)) = (&self.cta_label, &self.cta_url) {
            parts.push(format!("\n{label}: {url}"));
        }
        parts.push(String::new());
        parts.push(
            self.footer_note
                .as_deref()
                .map(strip_tags)
                .unwrap_or_else(|| DEFAULT_TEXT_FOOTER.to_owned()),
        );

        parts
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Mailable for Email {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .from(self.from.clone().unwrap_or_else(|| from_address(None)))
            .subject(&self.subject)
            .html(self.html())
            .text(self.text()))
    }
}

/// Sends now and returns the provider's message ID. Suppressed addresses are skipped, and the
/// Playwright mailbox records the email instead of sending when end-to-end tests run.
pub async fn send(email: Email) -> laravel::Result<Option<String>> {
    if is_suppressed(&email.to).await? {
        return Ok(None);
    }
    if record_playwright_email(&email).await? {
        return Ok(Some(format!("playwright-{}", laravel::str::uuid())));
    }

    let to = email.to.clone();
    let sent = mail::to(to.as_str()).send(email).await?;

    Ok(sent.id().map(str::to_owned))
}

pub async fn is_suppressed(email: &str) -> laravel::Result<bool> {
    let email = email.to_lowercase();
    Ok(db::query!("SELECT 1 FROM suppressions WHERE email = {email}")
        .select_one()
        .await?
        .is_some())
}

/// Playwright's local mailbox: tests follow the same links and codes a person receives.
async fn record_playwright_email(email: &Email) -> laravel::Result<bool> {
    let enabled = std::env::var("PLAYWRIGHT_TEST").is_ok_and(|v| v == "1");
    if !enabled || laravel::config().app.env.is_production() {
        return Ok(false);
    }

    let directory = laravel::config().app.base_path.join("../.playwright/outbox");
    tokio::fs::create_dir_all(&directory)
        .await
        .map_err(laravel::Error::from)?;
    let now = laravel::now();
    let name = format!("{}-{}.json", now.timestamp().as_millisecond(), laravel::str::uuid());
    let record = serde_json::json!({
        "to": email.to.to_lowercase(),
        "subject": email.subject,
        "ctaUrl": email.cta_url,
        "code": email.code,
        "createdAt": crate::audit::iso_now(),
    });

    let temporary = directory.join(format!("{name}.tmp"));
    tokio::fs::write(&temporary, record.to_string())
        .await
        .map_err(laravel::Error::from)?;
    tokio::fs::rename(&temporary, directory.join(name))
        .await
        .map_err(laravel::Error::from)?;

    Ok(true)
}

pub fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#039;")
}

fn strip_tags(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut in_tag = false;
    for c in value.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// `Date.prototype.toDateString`, e.g. "Tue Mar 04 2026".
pub fn date_string(at: Timestamp) -> String {
    at.strftime("%a %b %d %Y").to_string()
}

// --- The emails ---------------------------------------------------------------------------

pub fn auth_email(to: &str, subject: &str, heading: &str, body: &str, cta_label: &str, cta_url: &str) -> Email {
    Email {
        to: to.to_owned(),
        subject: subject.to_owned(),
        heading: heading.to_owned(),
        body: body.to_owned(),
        cta_label: Some(cta_label.to_owned()),
        cta_url: Some(cta_url.to_owned()),
        ..Email::default()
    }
}

/// Sends the verification link in Recruvault's own wording, through the same path as every other
/// email, so suppressions and the test mailbox apply. Already-verified users get nothing.
pub async fn send_verification(
    verification: &laravel::auth::EmailVerification<crate::models::User>,
    user: &crate::models::User,
) -> laravel::Result<()> {
    use laravel::auth::MustVerifyEmail;
    if user.has_verified_email() {
        return Ok(());
    }
    let url = verification.url(user)?;
    send(auth_email(
        &user.email,
        "Verify your email: Recruvault",
        "Verify your email",
        "Confirm your email address to activate your Recruvault account.",
        "Verify email",
        &url,
    ))
    .await
    .map(|_| ())
}

/// Sends a password reset link when the address has an account; silent otherwise, so the
/// response never says whether an account exists.
pub async fn send_password_reset(
    passwords: &laravel::auth::Passwords<crate::models::User>,
    email: &str,
) -> laravel::Result<()> {
    passwords
        .send_reset_link_with(email, async |user, token| {
            let url = crate::domain::tokens::app_url(&format!(
                "/reset-password/{token}?email={}",
                url::form_urlencoded::byte_serialize(email.as_bytes()).collect::<String>()
            ));
            send(auth_email(
                &user.email,
                "Reset your Recruvault password",
                "Reset your password",
                "Use this secure link to choose a new password. It expires in one hour. If you did not request this, you can ignore this email.",
                "Reset password",
                &url,
            ))
            .await
            .map(|_| ())
        })
        .await
}

pub fn org_invitation(
    to: &str,
    org: &OrgSender,
    role: &str,
    inviter: Option<&str>,
    link: &str,
    expires_at: Timestamp,
) -> Email {
    let inviter = inviter
        .map(|name| format!("{} invited you", escape(name)))
        .unwrap_or_else(|| "You have been invited".into());
    let org_name = escape(&org.org_name);

    Email {
        to: to.to_owned(),
        from: Some(from_address(Some(org))),
        subject: format!("Join {} on Recruvault", org.org_name),
        heading: format!("Join {org_name} on Recruvault"),
        body: format!(
            "{inviter} to join <strong>{org_name}</strong> as {}. Sign in or create an account with this email address to accept. The invitation works once and expires on {}. You will also need the organisation's encryption key from its owner before you can open records.",
            escape(role),
            date_string(expires_at)
        ),
        cta_label: Some("Accept invitation".into()),
        cta_url: Some(link.to_owned()),
        footer_note: Some("If you did not expect this invitation, ignore this email. Links in Recruvault emails only ever point to your Recruvault domain.".into()),
        ..Email::default()
    }
}

pub fn request_invite(
    to: &str,
    org: &OrgSender,
    request_title: &str,
    link: &str,
    expires_at: Option<Timestamp>,
) -> Email {
    let (org_name, title) = (escape(&org.org_name), escape(request_title));
    let expiry = expires_at
        .map(|at| format!(" This link expires on {}.", date_string(at)))
        .unwrap_or_default();

    Email {
        to: to.to_owned(),
        from: Some(from_address(Some(org))),
        subject: format!("{} has requested information securely — {request_title}", org.org_name),
        heading: format!("{org_name} sent you a secure request"),
        body: format!(
            "{org_name} is requesting information for <strong>{title}</strong> through Recruvault, a secure vault — nothing sensitive travels by email. Open the secure link to see who is asking, why, and exactly what is requested before you share anything.{expiry}"
        ),
        cta_label: Some("Open secure request".into()),
        cta_url: Some(link.to_owned()),
        ..Email::default()
    }
}

pub fn otp(to: &str, code: &str, org: &OrgSender) -> Email {
    Email {
        to: to.to_owned(),
        from: Some(from_address(Some(org))),
        subject: "Your Recruvault verification code".into(),
        heading: "Your verification code".into(),
        body: "Enter this code to open the secure request. It expires in 10 minutes.".into(),
        code: Some(code.to_owned()),
        footer_note: Some("Recruvault will never ask you for this code by email, phone, or message. If you did not request it, ignore this email.".into()),
        ..Email::default()
    }
}

pub fn submission_received(to: &str, org: &OrgSender, request_title: &str, retention_days: i32) -> Email {
    Email {
        to: to.to_owned(),
        from: Some(from_address(Some(org))),
        subject: format!("Submission received — {request_title}"),
        heading: "Your submission was received".into(),
        body: format!(
            "Your response to <strong>{}</strong> from {} was submitted securely. It is encrypted, access is audited, and it will be automatically deleted {retention_days} days after submission. You can request earlier deletion at any time from your Recruvault account or by contacting the organisation.",
            escape(request_title),
            escape(&org.org_name)
        ),
        ..Email::default()
    }
}

pub fn recruiter_submission_alert(to: &str, request_title: &str, review_url: &str) -> Email {
    Email {
        to: to.to_owned(),
        subject: format!("New submission — {request_title}"),
        heading: "A new submission arrived".into(),
        body: format!(
            "A candidate has responded to <strong>{}</strong>. Review it securely in Recruvault.",
            escape(request_title)
        ),
        cta_label: Some("Review submission".into()),
        cta_url: Some(review_url.to_owned()),
        ..Email::default()
    }
}

pub struct JobMatch<'a> {
    pub request_title: &'a str,
    pub location: Option<&'a str>,
    pub match_score: i32,
    pub matched_skills: &'a [String],
    pub roles_url: &'a str,
}

pub fn job_match_alert(to: &str, org: &OrgSender, m: JobMatch<'_>) -> Email {
    let skills = m
        .matched_skills
        .iter()
        .map(|s| escape(s))
        .collect::<Vec<_>>()
        .join(", ");
    let location = m.location.map(|l| format!(" in {}", escape(l))).unwrap_or_default();
    let skills_text = if skills.is_empty() {
        String::new()
    } else {
        format!(" Matching skills: {skills}.")
    };

    Email {
        to: to.to_owned(),
        from: Some(from_address(Some(org))),
        subject: format!("New role matching your job alerts — {}", m.request_title),
        heading: "A role matches your job alerts".into(),
        body: format!(
            "<strong>{}</strong> from {}{location} matched {}% of the role skills in your alert preferences.{skills_text} Recruvault has not shared your identity, profile, or documents with the recruiter. Review the listing before deciding whether to proceed.",
            escape(m.request_title),
            escape(&org.org_name),
            m.match_score
        ),
        cta_label: Some("Review matching role".into()),
        cta_url: Some(m.roles_url.to_owned()),
        footer_note: Some("You received this because you opted in to Recruvault job alerts. Sign in and open Applications to change or stop your alerts at any time.".into()),
        ..Email::default()
    }
}

pub fn expiry_reminder(to: &str, org: &OrgSender, request_title: &str, link: &str, expires_at: Timestamp) -> Email {
    Email {
        to: to.to_owned(),
        from: Some(from_address(Some(org))),
        subject: format!("Reminder: secure request expiring — {request_title}"),
        heading: "This secure request expires soon".into(),
        body: format!(
            "The secure request for <strong>{}</strong> from {} expires on {}. After that the link stops working.",
            escape(request_title),
            escape(&org.org_name),
            date_string(expires_at)
        ),
        cta_label: Some("Open secure request".into()),
        cta_url: Some(link.to_owned()),
        ..Email::default()
    }
}

pub fn talent_pool_renewal(to: &str, org: &OrgSender, link: &str, expires_at: Timestamp) -> Email {
    let org_name = escape(&org.org_name);
    Email {
        to: to.to_owned(),
        from: Some(from_address(Some(org))),
        subject: format!("Stay in {}'s talent pool?", org.org_name),
        heading: format!("Keep {org_name} able to contact you?"),
        body: format!(
            "You asked {org_name} to keep you in mind for future roles. That permission ends on {}. Renew it for another 12 months with one click, or do nothing and it lapses on its own. {org_name} only ever sees the skills, locations, clearance level and availability you chose to share.",
            date_string(expires_at)
        ),
        cta_label: Some("Renew for 12 months".into()),
        cta_url: Some(link.to_owned()),
        footer_note: Some("You can withdraw this permission at any time from Applications in your Recruvault account. Links in Recruvault emails only ever point to your Recruvault domain.".into()),
        ..Email::default()
    }
}

pub fn erasure_confirmation(to: &str) -> Email {
    Email {
        to: to.to_owned(),
        subject: "Your data has been deleted — Recruvault".into(),
        heading: "Deletion confirmed".into(),
        body: "Your Recruvault account has been deleted. Sign-in methods, sessions, and API keys were revoked, encryption keys for your career record were destroyed, and stored files are queued for removal. A metadata-only audit record remains. This does not erase copies that were already in a backup taken before deletion; those copies age out with the backup window and cannot be opened once the keys are gone. The deleted account cannot sign in again.".into(),
        ..Email::default()
    }
}

/// Applies a Resend bounce or complaint: suppress the address and mark the delivery. Idempotent,
/// so webhook retries are harmless.
pub async fn apply_email_event(kind: &str, email: &str, message_id: Option<&str>) -> laravel::Result<()> {
    if kind != "email.bounced" && kind != "email.complained" {
        return Ok(());
    }
    let email = email.to_lowercase();
    let now: Timestamp = laravel::now().into();

    db::transaction(async |_| {
        db::query!("INSERT INTO suppressions (email, reason) VALUES ({email}, {kind}) ON CONFLICT DO NOTHING")
            .insert()
            .await?;
        match message_id {
            Some(id) => {
                db::query!(
                    "UPDATE deliveries SET status = 'bounced', updated_at = {now} WHERE provider_message_id = {id}"
                )
                .update()
                .await?
            }
            None => {
                db::query!("UPDATE deliveries SET status = 'bounced', updated_at = {now} WHERE recipient = {email}")
                    .update()
                    .await?
            }
        };
        Ok(())
    })
    .await
}

pub fn shared_domain() -> String {
    Recruvault::current().shared_sending_domain
}
