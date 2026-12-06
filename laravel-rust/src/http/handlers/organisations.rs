use laravel::auth::{Auth, Authenticated};
use laravel::db;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Deserialize;

use crate::access::guards::{self, Denied};
use crate::access::rbac::Permission;
use crate::crypto::enrollment::{KeyForm, read_enrollment_key};
use crate::crypto::{unlock, vault};
use crate::domain::organisations::{self, InvitationState, Settings, SetupInput};
use crate::http::RequestMeta;
use crate::http::handlers::links::mask_email;
use crate::http::handlers::vault::mark_signed_in;
use crate::models::{Membership, OrgRole, User};

fn with_cookie(redirect: Redirect, cookie: Option<laravel::cookie::Cookie>) -> Redirect {
    match cookie {
        Some(cookie) => redirect.with_cookie(cookie),
        None => redirect,
    }
}

async fn session_expiry() -> laravel::time::Timestamp {
    let minutes = laravel::config().session.lifetime.as_secs() as i64 / 60;
    let now: laravel::time::Timestamp = laravel::now().into();
    now.checked_add(laravel::time::SignedDuration::from_mins(minutes.max(1)))
        .unwrap_or(now)
}

// --- First-owner setup --------------------------------------------------------------------

pub async fn setup_page(auth: Auth<User>) -> laravel::Result<Response> {
    if organisations::is_bootstrapped().await? {
        return Ok(Redirect::to("/sign-in").into_response());
    }
    let user = auth.user().await?;

    Ok(inertia::render(
        "setup/Setup",
        props! {
            signedIn => user.is_some(),
            emailVerified => user.as_ref().is_some_and(|u| u.email_verified),
            email => user.map(|u| u.email),
        },
    )
    .into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupForm {
    #[serde(default)]
    first_name: String,
    #[serde(default)]
    last_name: String,
    #[serde(default)]
    organisation_name: String,
    #[serde(default)]
    bootstrap_token: String,
    #[serde(flatten)]
    key: KeyForm,
}

pub async fn setup(
    Authenticated(user): Authenticated<User>,
    session: Session,
    Json(body): Json<serde_json::Value>,
) -> laravel::Result<Redirect> {
    let form: SetupForm = crate::http::decode(body)?;
    let existing_key = form
        .key
        .encryption_key
        .as_deref()
        .and_then(|k| vault::parse_customer_key(k).ok());
    // A fresh install needs a valid new key; validate it before any write...
    let new_key = if form.key.key_backup_ack.is_some() {
        Some(read_enrollment_key(&form.key).map_err(|error| laravel::abort_with(422, error))?)
    } else {
        None
    };

    let done = organisations::complete_setup(
        &user,
        SetupInput {
            first_name: &form.first_name,
            last_name: &form.last_name,
            organisation_name: &form.organisation_name,
            token: &form.bootstrap_token,
            new_key,
            existing_key,
        },
    )
    .await?;

    mark_signed_in(&session);
    let cookie = unlock::establish(done.vault_key_id, &done.crk, session_expiry().await).await?;
    Ok(with_cookie(Redirect::to("/dashboard"), cookie))
}

// --- Onboarding ---------------------------------------------------------------------------

pub async fn onboarding_page(Authenticated(user): Authenticated<User>) -> laravel::Result<Response> {
    if !user.is_org() {
        return Ok(Redirect::to("/overview").into_response());
    }
    if !user.email_verified {
        return Ok(Redirect::to("/verify-email").into_response());
    }
    if Membership::query()
        .filter(Membership::user_id.eq(user.id.as_str()))
        .exists()
        .await?
    {
        return Ok(Redirect::to("/dashboard").into_response());
    }
    Ok(inertia::render("setup/Onboarding", props! {}).into_response())
}

#[derive(Deserialize)]
pub struct CreateOrganisation {
    #[serde(default)]
    name: String,
    #[serde(flatten)]
    key: KeyForm,
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Json(body): Json<serde_json::Value>,
) -> laravel::Result<Redirect> {
    let form: CreateOrganisation = crate::http::decode(body)?;
    let key = read_enrollment_key(&form.key).map_err(|error| laravel::abort_with(422, error))?;
    let (_, vault_key_id) = organisations::create(&user, &form.name, &key).await?;

    let cookie = unlock::establish(vault_key_id, &key.crk, session_expiry().await).await?;
    Ok(with_cookie(Redirect::to("/dashboard"), cookie))
}

// --- Invitations --------------------------------------------------------------------------

pub async fn invitation_page(Params(token): Params<String>, auth: Auth<User>) -> laravel::Result<Page> {
    let key = format!("invite:view:{}", RequestMeta::current().ip_or_marker());
    if rate_limit::attempt(&key, Limit::per_minute(30)).await?.is_err() {
        return Ok(inertia::render("invitations/Show", props! { state => "throttled" }));
    }

    let Some(found) = organisations::find_invitation(&token).await? else {
        return Ok(inertia::render("invitations/Show", props! { state => "invalid" }));
    };
    let state = match found.state {
        InvitationState::Open => "open",
        InvitationState::Accepted => "accepted",
        InvitationState::Revoked => "revoked",
        InvitationState::Expired => "expired",
    };
    let user = auth.user().await?;
    let signed_in_match = user.as_ref().map(|u| u.email.to_lowercase() == found.email);
    let blocked = match &user {
        Some(user) if signed_in_match == Some(true) => {
            if Membership::query()
                .filter(Membership::user_id.eq(user.id.as_str()))
                .exists()
                .await?
            {
                Some("member")
            } else if organisations::candidate_record_for(&user.id).await?.1 {
                Some("career_record")
            } else {
                None
            }
        }
        _ => None,
    };

    Ok(inertia::render(
        "invitations/Show",
        props! {
            state => state,
            token => token,
            orgName => found.org_name,
            role => found.role,
            maskedEmail => mask_email(&found.email),
            signedIn => user.is_some(),
            emailMatches => signed_in_match,
            emailVerified => user.as_ref().is_some_and(|u| u.email_verified),
            needsPassword => user.as_ref().is_some_and(|u| u.password.is_some()),
            blocked => blocked,
        },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct AcceptInvitation {
    pub password: Option<Password>,
}

/// A password set before this address was proven may belong to someone who pre-registered it, so
/// accepting needs it. A person who only controls the inbox resets it first, which revokes the
/// other sessions.
pub async fn accept(
    Params(token): Params<String>,
    auth: Auth<User>,
    session: Session,
    Valid(form): Valid<AcceptInvitation>,
) -> laravel::Result<Redirect> {
    let key = format!("invite:accept:{}", RequestMeta::current().ip_or_marker());
    rate_limit::attempt(&key, Limit::per_minute(10)).await??;
    let user = auth.user().await?.ok_or(Denied::SignIn)?;
    rate_limit::attempt(&format!("invite:accept:user:{}", user.id), Limit::per(10, 15.minutes())).await??;

    if user.password.is_some() {
        let password = form
            .password
            .ok_or_else(|| laravel::abort_with(422, "Enter your account password to accept."))?;
        if !auth.check_password(&password).await? {
            laravel::validation::invalid!(password => "That password is not correct.");
        }
    }

    organisations::accept_invitation(&user, &token, &session.id()).await?;
    inertia::flash(
        "toast",
        "You've joined the organisation. Unlock its encryption key to open records.",
    )?;
    Ok(Redirect::to("/vault/unlock"))
}

#[laravel::input]
#[validate(authenticated)]
pub struct InviteMember {
    #[transform(lowercase)]
    #[validate(required, email)]
    pub email: String,
    pub role: OrgRole,
}

pub async fn invite(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<InviteMember>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::UsersManage)).await?;
    organisations::invite(&ctx, &form.email, form.role).await?;
    inertia::flash("toast", format!("Invitation sent to {}.", form.email))?;
    Ok(Redirect::back())
}

pub async fn revoke_invitation(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::UsersManage)).await?;
    organisations::revoke_invitation(&ctx, id).await?;
    inertia::flash("toast", "Invitation revoked.")?;
    Ok(Redirect::back())
}

// --- Members and settings -----------------------------------------------------------------

#[laravel::input]
#[validate(authenticated)]
pub struct ChangeRole {
    pub role: OrgRole,
}

pub async fn update_member(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<ChangeRole>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::UsersManage)).await?;
    organisations::update_member_role(&ctx, id, form.role).await?;
    inertia::flash("toast", "Role updated.")?;
    Ok(Redirect::back())
}

pub async fn remove_member(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::UsersManage)).await?;
    organisations::remove_member(&ctx, id).await?;
    inertia::flash("toast", "Member removed.")?;
    Ok(Redirect::back())
}

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateSettings {
    #[validate(required, min_value(1), max_value(3650))]
    pub retention_days: i32,
    pub purge_on_close: Option<String>,
    #[validate(max_length(120))]
    pub sender_name: Option<String>,
    #[validate(max_length(253))]
    pub sending_domain: Option<String>,
}

pub async fn update_settings(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<UpdateSettings>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RetentionManage)).await?;
    organisations::update_settings(
        &ctx,
        Settings {
            retention_days: form.retention_days,
            purge_on_close: form.purge_on_close.is_some(),
            sender_name: form.sender_name,
            sending_domain: form.sending_domain,
        },
    )
    .await?;
    inertia::flash("toast", "Settings saved.")?;
    Ok(Redirect::back())
}

pub async fn verify_domain(Authenticated(user): Authenticated<User>) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RetentionManage)).await?;
    if organisations::verify_domain(&ctx).await? {
        inertia::flash("toast", "Sending domain verified.")?;
    } else {
        inertia::flash("error", "DNS records are not in place yet. Add them and retry.")?;
    }
    Ok(Redirect::back())
}

// --- Settings page ------------------------------------------------------------------------

pub async fn settings_page(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::UsersManage)).await?;
    let org = crate::models::Organisation::find(ctx.org_id)
        .await?
        .ok_or_else(|| laravel::abort(404))?;

    // An unverified custom domain shows the DNS records Resend wants, so the admin can copy them.
    let dns = match (&org.sending_domain_verified_at, &org.resend_domain_id) {
        (None, Some(id)) if org.sending_domain.is_some() && crate::mail::resend_domains::enabled() => {
            crate::mail::resend_domains::records(id)
                .await
                .map(|(_, records)| records)
                .unwrap_or_default()
        }
        _ => Vec::new(),
    };

    let org_id = ctx.org_id;
    let members = db::query!(
        "SELECT m.id, m.role, u.name, u.email FROM memberships m JOIN \"user\" u ON u.id = m.user_id WHERE m.org_id = {org_id} ORDER BY u.name"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(serde_json::json!({
            "id": r.try_get::<Uuid>("id")?, "role": r.try_get::<String>("role")?,
            "name": r.try_get::<String>("name")?, "email": r.try_get::<String>("email")?,
        }))
    })
    .collect::<laravel::Result<Vec<_>>>()?;

    let now: Timestamp = laravel::now().into();
    let invitations = db::query!(
        "SELECT id, email, role, expires_at FROM org_invitations
         WHERE org_id = {org_id} AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > {now} ORDER BY created_at DESC"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(serde_json::json!({
            "id": r.try_get::<Uuid>("id")?, "email": r.try_get::<String>("email")?,
            "role": r.try_get::<String>("role")?, "expiresAt": r.try_get::<Timestamp>("expires_at")?,
        }))
    })
    .collect::<laravel::Result<Vec<_>>>()?;

    let manages_backups =
        ctx.role == OrgRole::Owner && organisations::platform_organisation_id().await? == Some(ctx.org_id);
    let backup = if manages_backups {
        Some(serde_json::json!({
            "config": crate::backups::public_config().await?,
            "runs": crate::backups::recent_runs(10).await?,
        }))
    } else {
        None
    };
    let keys = if ctx.can(Permission::ApiManage) {
        crate::api::keys::list(crate::api::keys::Owner::Organisation, ctx.org_id, &ctx.user_id).await?
    } else {
        Vec::new()
    };

    Ok(inertia::render(
        "dashboard/Settings",
        props! {
            shell => crate::http::shell::org(&ctx),
            org => serde_json::json!({
                "name": org.name, "retentionDays": org.retention_days, "purgeOnClose": org.purge_on_close,
                "senderName": org.branding.get("senderName"), "sendingDomain": org.sending_domain,
                "sendingDomainVerifiedAt": org.sending_domain_verified_at,
            }),
            dns => dns,
            members => members,
            invitations => invitations,
            assignableRoles => crate::access::rbac::ASSIGNABLE_ROLES,
            backup => backup,
            canManageApi => ctx.can(Permission::ApiManage),
            keys => keys,
            courtesy => crate::domain::courtesy::settings(ctx.org_id).await?,
        },
    ))
}
