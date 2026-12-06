//! Organisations, membership, teammate invitations, and the one-time platform setup.

use laravel::db;
use laravel::str::Uuid;
use laravel::time::{SignedDuration, Timestamp, ToSpan};
use sha2::{Digest, Sha256};

use crate::access::guards::OrgContext;
use crate::access::rbac::{ASSIGNABLE_ROLES, Permission, can};
use crate::audit::{self, Entry};
use crate::crypto::enrollment::EnrolledKey;
use crate::crypto::keys::{self, NewVault, sha256_hex, token_matches};
use crate::domain::tokens::invitation_link_token;
use crate::http::RequestMeta;
use crate::jobs::DeliverInvitation;
use crate::models::{ActorType, OrgRole, User};

pub const INVITATION_TTL: SignedDuration = SignedDuration::from_hours(7 * 24);
/// Advisory lock shared by every first-owner bootstrap attempt.
pub const BOOTSTRAP_LOCK: i64 = 814_726_391;

fn now() -> Timestamp {
    laravel::now().into()
}

fn refuse(message: &str) -> laravel::Error {
    laravel::abort_with(422, message)
}

pub fn slugify(name: &str) -> String {
    slugify_at(name, laravel::now().timestamp().as_millisecond())
}

fn slugify_at(name: &str, millis: i64) -> String {
    let base: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let suffix = &hex::encode(Sha256::digest(format!("{name}:{millis}")))[..6];
    format!("{}-{suffix}", if base.is_empty() { "organisation" } else { &base })
}

async fn audit_org(org_id: Uuid, actor: &str, action: &str, target_type: &str, target_id: &str) -> laravel::Result<()> {
    audit::record(
        Entry::new(ActorType::OrgUser, Some(actor), action, target_type, Some(target_id))
            .org(org_id)
            .meta(&RequestMeta::current()),
    )
    .await
}

/// The consumed bootstrap row is the only record that setup is done. Installs that predate it and
/// already have an owner are backfilled once; only completed setup can create an owner.
pub async fn is_bootstrapped() -> laravel::Result<bool> {
    let consumed = db::query!("SELECT 1 FROM platform_bootstrap WHERE id = 'platform' AND consumed_at IS NOT NULL")
        .select_one()
        .await?;
    if consumed.is_some() {
        return Ok(true);
    }

    let owner: Option<String> = db::query!("SELECT user_id FROM memberships WHERE role = 'owner' LIMIT 1")
        .scalar()
        .await?;
    let Some(owner) = owner else { return Ok(false) };
    let at = now();
    db::query!(
        "INSERT INTO platform_bootstrap (id, token_hash, consumed_at, consumed_by_user_id) VALUES ('platform', 'pre-bootstrap-install', {at}, {owner})
         ON CONFLICT (id) DO UPDATE SET consumed_at = EXCLUDED.consumed_at"
    )
    .insert()
    .await?;
    Ok(true)
}

/// The organisation whose owner completed setup. Platform-wide controls such as backups belong
/// to it alone.
pub async fn platform_organisation_id() -> laravel::Result<Option<Uuid>> {
    db::query!(
        "SELECT m.org_id FROM platform_bootstrap b JOIN memberships m ON m.user_id = b.consumed_by_user_id
         WHERE b.id = 'platform' AND b.consumed_at IS NOT NULL LIMIT 1"
    )
    .scalar()
    .await
}

/// Creates an organisation for a fresh, verified organisation account. Closed until the
/// operator-held bootstrap completes, so it can never claim the installation.
pub async fn create(user: &User, name: &str, key: &EnrolledKey) -> laravel::Result<(Uuid, Uuid)> {
    if !user.is_org() {
        return Err(laravel::abort_with(403, "Organisation account required."));
    }
    if !user.email_verified {
        return Err(laravel::abort_with(403, "Verify your email address before continuing."));
    }
    if !is_bootstrapped().await? {
        return Err(refuse("Recruvault setup has not been completed."));
    }
    let name = name.trim();
    if name.is_empty() {
        return Err(refuse("Organisation name is required."));
    }

    let user_id = &user.id;
    let created = db::transaction(async |_| {
        // Serialise organisation creation and invitation accepts for this account...
        db::query!("SELECT id FROM \"user\" WHERE id = {user_id} FOR UPDATE")
            .select()
            .await?;
        if db::query!("SELECT 1 FROM memberships WHERE user_id = {user_id}")
            .select_one()
            .await?
            .is_some()
        {
            return Err(refuse("You already belong to an organisation."));
        }

        let slug = slugify(name);
        let org_id: Uuid = db::query!("INSERT INTO organisations (name, slug) VALUES ({name}, {slug}) RETURNING id")
            .scalar()
            .await?
            .expect("org");
        db::query!("INSERT INTO memberships (org_id, user_id, role) VALUES ({org_id}, {user_id}, 'owner')")
            .insert()
            .await?;
        let vault = keys::insert_vault_key(NewVault {
            kdf: key.kdf,
            kdf_salt: key.kdf_salt.as_deref(),
            kdf_params: key.kdf_params,
            ..NewVault::active("organisation", org_id, &key.crk)
        })
        .await?;
        Ok((org_id, vault.id))
    })
    .await?;

    audit_org(
        created.0,
        user_id,
        "organisation.created",
        "organisation",
        &created.0.to_string(),
    )
    .await?;
    Ok(created)
}

/// Open invitations carry their sender's authority, so they end with it.
async fn revoke_invitations_sent_by(org_id: Uuid, user_id: &str) -> laravel::Result<()> {
    let at = now();
    db::query!(
        "UPDATE org_invitations SET revoked_at = {at}
         WHERE org_id = {org_id} AND invited_by = {user_id} AND accepted_at IS NULL AND revoked_at IS NULL"
    )
    .update()
    .await?;
    Ok(())
}

async fn remove_shares_for(org_id: Uuid, user_id: &str) -> laravel::Result<()> {
    db::query!(
        "DELETE FROM submission_shares WHERE user_id = {user_id}
           AND submission_id IN (SELECT s.id FROM submissions s JOIN requests r ON r.id = s.request_id WHERE r.org_id = {org_id})"
    )
    .delete()
    .await?;
    Ok(())
}

async fn membership_in(ctx: &OrgContext, membership_id: Uuid) -> laravel::Result<(String, OrgRole)> {
    let org_id = ctx.org_id;
    let row = db::query!("SELECT user_id, role FROM memberships WHERE id = {membership_id} AND org_id = {org_id}")
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort_with(404, "Membership not found."))?;
    let role: OrgRole = serde_json::from_value(serde_json::Value::String(row.try_get("role")?))?;
    Ok((row.try_get("user_id")?, role))
}

pub async fn update_member_role(ctx: &OrgContext, membership_id: Uuid, role: OrgRole) -> laravel::Result<()> {
    if !ASSIGNABLE_ROLES.contains(&role) {
        return Err(refuse("Invalid role."));
    }
    let (user_id, current) = membership_in(ctx, membership_id).await?;
    if current == OrgRole::Owner {
        return Err(refuse("The owner role cannot be changed here."));
    }

    let role_name = serde_json::to_value(role)?.as_str().unwrap_or_default().to_owned();
    db::transaction(async |_| {
        db::query!("UPDATE memberships SET role = {role_name} WHERE id = {membership_id}")
            .update()
            .await?;
        if !can(role, Permission::UsersManage) {
            revoke_invitations_sent_by(ctx.org_id, &user_id).await?;
        }
        // Shares grant reviewer access; a former reviewer doesn't keep them under another role...
        if current == OrgRole::Reviewer && role != OrgRole::Reviewer {
            remove_shares_for(ctx.org_id, &user_id).await?;
        }
        Ok(())
    })
    .await?;

    audit_org(
        ctx.org_id,
        &ctx.user_id,
        "membership.role_changed",
        "membership",
        &membership_id.to_string(),
    )
    .await
}

/// Removal and key revocation commit together, so there's no window where the member is gone but
/// their keys still work.
pub async fn remove_member(ctx: &OrgContext, membership_id: Uuid) -> laravel::Result<()> {
    let (user_id, role) = membership_in(ctx, membership_id).await?;
    if role == OrgRole::Owner {
        return Err(refuse("The owner cannot be removed."));
    }

    db::transaction(async |_| {
        let (org_id, at) = (ctx.org_id, now());
        db::query!("DELETE FROM memberships WHERE id = {membership_id}").delete().await?;
        db::query!("UPDATE api_keys SET revoked_at = {at} WHERE org_id = {org_id} AND user_id = {user_id} AND revoked_at IS NULL").update().await?;
        revoke_invitations_sent_by(org_id, &user_id).await?;
        remove_shares_for(org_id, &user_id).await
    })
    .await?;

    audit_org(
        ctx.org_id,
        &ctx.user_id,
        "membership.removed",
        "membership",
        &membership_id.to_string(),
    )
    .await
}

pub struct Settings {
    pub retention_days: i32,
    pub purge_on_close: bool,
    pub sender_name: Option<String>,
    pub sending_domain: Option<String>,
}

pub async fn update_settings(ctx: &OrgContext, settings: Settings) -> laravel::Result<()> {
    if !(1..=3650).contains(&settings.retention_days) {
        return Err(refuse("Retention must be between 1 and 3650 days."));
    }
    let org = crate::models::Organisation::find(ctx.org_id)
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    let domain = settings
        .sending_domain
        .map(|d| d.trim().to_lowercase())
        .filter(|d| !d.is_empty());
    let changed = domain != org.sending_domain;
    let mut resend_id = org.resend_domain_id.clone();

    // Registering the domain with Resend is best-effort; failure mustn't block other settings...
    if changed && crate::mail::resend_domains::enabled() {
        if let Some(id) = &org.resend_domain_id {
            crate::mail::resend_domains::remove(id).await;
        }
        resend_id = match &domain {
            Some(domain) => match crate::mail::resend_domains::create(domain).await {
                Ok(id) => Some(id),
                Err(error) => {
                    tracing::error!(org_id = %ctx.org_id, %error, "resend domain registration failed");
                    return Err(refuse("Could not register the sending domain with Resend."));
                }
            },
            None => None,
        };
    }

    let mut branding = org.branding.clone();
    match settings
        .sender_name
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
    {
        Some(name) => branding["senderName"] = serde_json::Value::String(name),
        None => {
            if let Some(object) = branding.as_object_mut() {
                object.remove("senderName");
            }
        }
    }
    let mode = if domain.is_some() { "custom_domain" } else { "shared" };
    // A changed domain always resets to unverified until DNS checks pass...
    let verified_at = if changed { None } else { org.sending_domain_verified_at };
    let (org_id, retention, purge) = (ctx.org_id, settings.retention_days, settings.purge_on_close);

    db::query!(
        "UPDATE organisations SET retention_days = {retention}, purge_on_close = {purge}, branding = {branding},
           sending_domain = {domain}, resend_domain_id = {resend_id}, sending_mode = {mode}, sending_domain_verified_at = {verified_at}
         WHERE id = {org_id}"
    )
    .update()
    .await?;

    audit_org(
        ctx.org_id,
        &ctx.user_id,
        "organisation.settings_updated",
        "organisation",
        &ctx.org_id.to_string(),
    )
    .await
}

pub async fn verify_domain(ctx: &OrgContext) -> laravel::Result<bool> {
    let org = crate::models::Organisation::find(ctx.org_id)
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    let id = org
        .resend_domain_id
        .ok_or_else(|| refuse("No sending domain is registered."))?;
    let verified = crate::mail::resend_domains::verify(&id)
        .await
        .map_err(|_| refuse("Could not reach Resend to verify the domain."))?;

    let (org_id, at) = (ctx.org_id, verified.then(now));
    db::query!("UPDATE organisations SET sending_domain_verified_at = {at} WHERE id = {org_id}")
        .update()
        .await?;
    audit_org(
        ctx.org_id,
        &ctx.user_id,
        "organisation.sending_domain_verified",
        "organisation",
        &ctx.org_id.to_string(),
    )
    .await?;

    Ok(verified)
}

// --- Invitations --------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvitationState {
    Open,
    Accepted,
    Revoked,
    Expired,
}

impl InvitationState {
    pub fn closed_message(self) -> &'static str {
        match self {
            Self::Accepted => "This invitation has already been used.",
            Self::Revoked | Self::Open => "This invitation was withdrawn. Ask the organisation for a new one.",
            Self::Expired => "This invitation has expired. Ask the organisation for a new one.",
        }
    }
}

pub fn invitation_state(accepted: bool, revoked: bool, expires_at: Timestamp) -> InvitationState {
    match () {
        _ if accepted => InvitationState::Accepted,
        _ if revoked => InvitationState::Revoked,
        _ if expires_at <= now() => InvitationState::Expired,
        _ => InvitationState::Open,
    }
}

pub async fn invite(ctx: &OrgContext, email: &str, role: OrgRole) -> laravel::Result<Uuid> {
    let email = email.trim().to_lowercase();
    if !crate::domain::requests::looks_like_email(&email) {
        return Err(refuse("Enter a valid email address."));
    }
    if !ASSIGNABLE_ROLES.contains(&role) {
        return Err(refuse("Invalid role."));
    }
    laravel::rate_limit::attempt(
        &format!("invite:create:{}", ctx.org_id),
        laravel::rate_limit::Limit::per(30, 60.minutes()),
    )
    .await??;

    let org_id = ctx.org_id;
    let member = db::query!(
        "SELECT 1 FROM memberships m JOIN \"user\" u ON u.id = m.user_id WHERE m.org_id = {org_id} AND lower(u.email) = {email}"
    )
    .select_one()
    .await?;
    if member.is_some() {
        return Err(refuse("That person is already a member."));
    }

    let invitation_id = laravel::str::uuid();
    let role_name = serde_json::to_value(role)?.as_str().unwrap_or_default().to_owned();
    let created = db::transaction(async |_| {
        let at = now();
        // An expired invitation no longer blocks a fresh one for the same address...
        db::query!(
            "UPDATE org_invitations SET revoked_at = {at}
             WHERE org_id = {org_id} AND email = {email} AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at <= {at}"
        )
        .update()
        .await?;

        let (_, token_hash) = invitation_link_token(invitation_id);
        let (inviter, expires) = (&ctx.user_id, at.checked_add(INVITATION_TTL).unwrap_or(at));
        let inserted: Option<Uuid> = db::query!(
            "INSERT INTO org_invitations (id, org_id, email, role, token_hash, invited_by, expires_at)
             VALUES ({invitation_id}, {org_id}, {email}, {role_name}, {token_hash}, {inviter}, {expires})
             ON CONFLICT DO NOTHING RETURNING id"
        )
        .scalar()
        .await?;
        if inserted.is_none() {
            return Ok(false);
        }
        DeliverInvitation { invitation_id }.dispatch().await?;
        Ok(true)
    })
    .await?;

    if !created {
        return Err(refuse(
            "An invitation to that address is already pending. Revoke it to send a new one.",
        ));
    }
    audit_org(
        org_id,
        &ctx.user_id,
        "invitation.created",
        "invitation",
        &invitation_id.to_string(),
    )
    .await?;
    Ok(invitation_id)
}

/// Works while the vault is locked, like other revocations.
pub async fn revoke_invitation(ctx: &OrgContext, invitation_id: Uuid) -> laravel::Result<()> {
    let (org_id, at) = (ctx.org_id, now());
    let revoked = db::query!(
        "UPDATE org_invitations SET revoked_at = {at}
         WHERE id = {invitation_id} AND org_id = {org_id} AND accepted_at IS NULL AND revoked_at IS NULL"
    )
    .update()
    .await?;
    if revoked == 0 {
        return Err(laravel::abort_with(404, "Invitation not found or no longer pending."));
    }
    audit_org(
        org_id,
        &ctx.user_id,
        "invitation.revoked",
        "invitation",
        &invitation_id.to_string(),
    )
    .await
}

pub struct FoundInvitation {
    pub id: Uuid,
    pub org_id: Uuid,
    pub org_name: String,
    pub email: String,
    pub role: String,
    pub state: InvitationState,
}

pub async fn find_invitation(token: &str) -> laravel::Result<Option<FoundInvitation>> {
    let hash = sha256_hex(token);
    let Some(row) = db::query!(
        "SELECT i.id, i.org_id, o.name, i.email, i.role, i.accepted_at IS NOT NULL AS accepted, i.revoked_at IS NOT NULL AS revoked, i.expires_at
         FROM org_invitations i JOIN organisations o ON o.id = i.org_id WHERE i.token_hash = {hash}"
    )
    .select_one()
    .await?
    else {
        return Ok(None);
    };

    Ok(Some(FoundInvitation {
        id: row.try_get("id")?,
        org_id: row.try_get("org_id")?,
        org_name: row.try_get("name")?,
        email: row.try_get("email")?,
        role: row.try_get("role")?,
        state: invitation_state(
            row.try_get("accepted")?,
            row.try_get("revoked")?,
            row.try_get("expires_at")?,
        ),
    }))
}

/// Whether this account holds a job seeker career record, which would be stranded behind an
/// organisation account. Returns the empty candidate account to remove when it converts.
pub async fn candidate_record_for(user_id: &str) -> laravel::Result<(Option<Uuid>, bool)> {
    let Some(id) = db::query!("SELECT id FROM candidate_accounts WHERE user_id = {user_id} FOR UPDATE")
        .scalar::<Uuid>()
        .await?
    else {
        return Ok((None, false));
    };

    let has_data = db::query!(
        "SELECT (
            EXISTS (SELECT 1 FROM submissions WHERE candidate_account_id = {id})
         OR EXISTS (SELECT 1 FROM wallet_items WHERE candidate_account_id = {id})
         OR EXISTS (SELECT 1 FROM wallet_documents WHERE candidate_account_id = {id})
         OR EXISTS (SELECT 1 FROM wallet_shares WHERE candidate_account_id = {id})
         OR EXISTS (SELECT 1 FROM saved_roles WHERE candidate_account_id = {id})
         OR EXISTS (SELECT 1 FROM job_alert_subscriptions WHERE candidate_account_id = {id})
         OR EXISTS (SELECT 1 FROM discovery_profiles WHERE candidate_account_id = {id})
         OR EXISTS (SELECT 1 FROM candidate_api_keys WHERE candidate_account_id = {id})
         OR EXISTS (SELECT 1 FROM vault_keys WHERE owner_type = 'candidate' AND owner_id = {id})
         OR EXISTS (SELECT 1 FROM data_keys WHERE owner_type = 'candidate' AND owner_id = {id})
        )"
    )
    .scalar::<bool>()
    .await?
    .unwrap_or(true);

    Ok((Some(id), has_data))
}

/// Accepts as the signed-in user: a verified matching address, no other organisation, and no
/// career record. Type change, membership and acceptance commit together, so it works once.
pub async fn accept_invitation(user: &User, token: &str, session_id: &str) -> laravel::Result<Uuid> {
    let found = find_invitation(token)
        .await?
        .ok_or_else(|| refuse("This invitation is not valid."))?;
    if found.state != InvitationState::Open {
        return Err(refuse(found.state.closed_message()));
    }
    if !user.email_verified {
        return Err(refuse("Verify your email address before accepting."));
    }
    if user.email.to_lowercase() != found.email {
        return Err(refuse("This invitation was sent to a different email address."));
    }

    let (user_id, invitation_id) = (&user.id, found.id);
    let org_id = db::transaction(async |_| {
        let row = db::query!(
            "SELECT org_id, role, invited_by, accepted_at IS NOT NULL AS accepted, revoked_at IS NOT NULL AS revoked, expires_at
             FROM org_invitations WHERE id = {invitation_id} FOR UPDATE"
        )
        .select_one()
        .await?
        .ok_or_else(|| refuse(InvitationState::Revoked.closed_message()))?;
        let state = invitation_state(row.try_get("accepted")?, row.try_get("revoked")?, row.try_get("expires_at")?);
        if state != InvitationState::Open {
            return Err(refuse(state.closed_message()));
        }

        db::query!("SELECT id FROM \"user\" WHERE id = {user_id} FOR UPDATE").select().await?;

        // The invitation carries its sender's authority, which ends when they leave or lose it...
        let (org_id, role, inviter): (Uuid, String, Option<String>) = (row.try_get("org_id")?, row.try_get("role")?, row.try_get("invited_by")?);
        let inviter_role: Option<String> = match &inviter {
            Some(inviter) => db::query!("SELECT role FROM memberships WHERE org_id = {org_id} AND user_id = {inviter}").scalar().await?,
            None => None,
        };
        let inviter_can = inviter_role
            .and_then(|r| serde_json::from_value::<OrgRole>(serde_json::Value::String(r)).ok())
            .is_some_and(|r| can(r, Permission::UsersManage));
        if !inviter_can {
            return Err(refuse(InvitationState::Revoked.closed_message()));
        }

        if db::query!("SELECT 1 FROM memberships WHERE user_id = {user_id}").select_one().await?.is_some() {
            return Err(refuse("This account already belongs to an organisation."));
        }
        let (candidate, has_data) = candidate_record_for(user_id).await?;
        if has_data {
            return Err(refuse(
                "This account holds a job seeker career record, so it cannot join an organisation. Ask the organisation to invite a different email address.",
            ));
        }
        if let Some(candidate) = candidate {
            db::query!("DELETE FROM candidate_accounts WHERE id = {candidate}").delete().await?;
        }

        let at = now();
        db::query!("UPDATE \"user\" SET account_type = 'org', updated_at = {at} WHERE id = {user_id}").update().await?;
        db::query!("INSERT INTO memberships (org_id, user_id, role) VALUES ({org_id}, {user_id}, {role})").insert().await?;
        db::query!("UPDATE org_invitations SET accepted_at = {at}, accepted_by = {user_id} WHERE id = {invitation_id}").update().await?;
        // Only this session joins the organisation; every other one signs in again...
        db::query!("DELETE FROM sessions WHERE user_id = {user_id} AND id <> {session_id}").delete().await?;

        Ok(org_id)
    })
    .await?;

    audit_org(
        org_id,
        user_id,
        "invitation.accepted",
        "invitation",
        &invitation_id.to_string(),
    )
    .await?;
    audit_org(org_id, user_id, "membership.added", "user", user_id).await?;
    Ok(org_id)
}

// --- First-owner setup --------------------------------------------------------------------

fn capability_ok(presented: &str, expected: Option<&str>) -> bool {
    expected.is_some_and(|expected| expected.len() >= 32 && !presented.is_empty() && token_matches(presented, expected))
}

pub struct SetupInput<'a> {
    pub first_name: &'a str,
    pub last_name: &'a str,
    pub organisation_name: &'a str,
    pub token: &'a str,
    pub new_key: Option<EnrolledKey>,
    pub existing_key: Option<[u8; 32]>,
}

pub struct SetupDone {
    pub org_id: Uuid,
    pub vault_key_id: Uuid,
    pub crk: Vec<u8>,
}

/// Throttles per client and globally. A forged `x-forwarded-for` can rotate the client key, so a
/// deployment-wide budget caps wrong guesses, and a valid operator token is never charged.
async fn setup_attempt_allowed(presented: &str) -> laravel::Result<bool> {
    use laravel::rate_limit::{self, Limit};
    let config = crate::config::recruvault::Recruvault::current();
    let window = Limit::per(5, 15.minutes());
    if rate_limit::attempt(&format!("bootstrap:{}", RequestMeta::current().ip_or_marker()), window)
        .await?
        .is_err()
    {
        return Ok(false);
    }
    if capability_ok(presented, config.bootstrap_token.as_deref())
        || capability_ok(presented, config.bootstrap_recovery_token.as_deref())
    {
        return Ok(true);
    }
    Ok(rate_limit::attempt("bootstrap:global", Limit::per(30, 15.minutes()))
        .await?
        .is_ok())
}

/// Completes the one-time bootstrap. The caller holds a verified session and the operator's
/// `BOOTSTRAP_TOKEN`. Account type, organisation, owner membership, vault key and the consumed
/// bootstrap row commit together under an advisory lock.
pub async fn complete_setup(user: &User, input: SetupInput<'_>) -> laravel::Result<SetupDone> {
    if !user.email_verified {
        return Err(refuse("Verify your email address before continuing."));
    }
    if input.token.is_empty() {
        return Err(refuse("Enter the bootstrap token."));
    }
    if !setup_attempt_allowed(input.token).await? {
        return Err(laravel::abort_with(429, "Too many setup attempts. Wait and try again."));
    }

    let config = crate::config::recruvault::Recruvault::current();
    let user_id = &user.id;
    let outcome = db::transaction(async |_| {
        db::query!("SELECT pg_advisory_xact_lock({BOOTSTRAP_LOCK})").statement().await?;
        let consumed = db::query!("SELECT 1 FROM platform_bootstrap WHERE id = 'platform' AND consumed_at IS NOT NULL").select_one().await?;
        let owner = db::query!("SELECT 1 FROM memberships WHERE role = 'owner' LIMIT 1").select_one().await?;
        if consumed.is_some() || owner.is_some() {
            return Err(refuse("Recruvault has already been set up. Sign in instead."));
        }

        // An organisation without an owner is an interrupted install; only the recovery token adopts it...
        let existing: Option<Uuid> = db::query!("SELECT id FROM organisations LIMIT 1").scalar().await?;
        let expected = if existing.is_some() { config.bootstrap_recovery_token.as_deref() } else { config.bootstrap_token.as_deref() };
        if !capability_ok(input.token, expected) {
            return Err(refuse("The bootstrap token is not valid."));
        }
        if db::query!("SELECT 1 FROM memberships WHERE user_id = {user_id}").select_one().await?.is_some()
            || db::query!("SELECT 1 FROM candidate_accounts WHERE user_id = {user_id}").select_one().await?.is_some()
        {
            return Err(refuse("Use a new account for the first owner."));
        }

        let org_id = match existing {
            Some(id) => id,
            None => {
                let name = input.organisation_name.trim();
                if name.is_empty() {
                    return Err(refuse("Enter your organisation name."));
                }
                let slug = slugify(name);
                db::query!("INSERT INTO organisations (name, slug) VALUES ({name}, {slug}) RETURNING id").scalar::<Uuid>().await?.expect("org")
            }
        };

        // An adopted organisation may already have a vault: prove the key, don't enrol over it...
        let (vault_key_id, crk) = match keys::active_vault("organisation", org_id).await? {
            Some(vault) => {
                let key = input
                    .existing_key
                    .filter(|key| crate::crypto::vault::verifier_matches(key, "organisation", &org_id.to_string(), &vault.verifier))
                    .ok_or_else(|| refuse("Enter the organisation's existing encryption key."))?;
                (vault.id, key.to_vec())
            }
            None => {
                let key = input.new_key.as_ref().ok_or_else(|| refuse("Setup changed while you were submitting. Try again."))?;
                let vault = keys::insert_vault_key(NewVault {
                    kdf: key.kdf,
                    kdf_salt: key.kdf_salt.as_deref(),
                    kdf_params: key.kdf_params,
                    ..NewVault::active("organisation", org_id, &key.crk)
                })
                .await?;
                (vault.id, key.crk.to_vec())
            }
        };

        let name = format!("{} {}", if input.first_name.trim().is_empty() { &user.name } else { input.first_name.trim() }, input.last_name.trim());
        let name = if input.first_name.trim().is_empty() && input.last_name.trim().is_empty() { user.name.clone() } else { name.trim().to_owned() };
        let (at, token_hash) = (now(), sha256_hex(input.token));
        db::query!("UPDATE \"user\" SET name = {name}, account_type = 'org', updated_at = {at} WHERE id = {user_id}").update().await?;
        db::query!("INSERT INTO memberships (org_id, user_id, role) VALUES ({org_id}, {user_id}, 'owner')").insert().await?;
        db::query!(
            "INSERT INTO platform_bootstrap (id, token_hash, consumed_at, consumed_by_user_id) VALUES ('platform', {token_hash}, {at}, {user_id})
             ON CONFLICT (id) DO UPDATE SET consumed_at = EXCLUDED.consumed_at, consumed_by_user_id = EXCLUDED.consumed_by_user_id"
        )
        .insert()
        .await?;

        Ok(SetupDone { org_id, vault_key_id, crk })
    })
    .await;

    match outcome {
        Ok(done) => {
            audit_org(
                done.org_id,
                user_id,
                "platform.setup_completed",
                "organisation",
                &done.org_id.to_string(),
            )
            .await?;
            Ok(done)
        }
        Err(error) => {
            audit::record(
                Entry::new(
                    ActorType::System,
                    Some(user_id),
                    "platform.setup_rejected",
                    "platform",
                    Some("platform"),
                )
                .meta(&RequestMeta::current()),
            )
            .await?;
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn slugs_are_url_safe_and_suffixed() {
        let slug = super::slugify_at("Acme & Sons, Pty Ltd!", 1);
        assert!(slug.starts_with("acme-sons-pty-ltd-"));
        assert_eq!(slug.len(), "acme-sons-pty-ltd-".len() + 6);
        assert!(super::slugify_at("!!!", 1).starts_with("organisation-"));
    }
}
