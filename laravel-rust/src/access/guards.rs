//! Data-layer authorisation. Every handler resolves its caller through these guards, so tenant
//! and ownership checks live here, not in the UI.

use laravel::db;
use laravel::errors::Status;
use laravel::str::Uuid;
use serde::Serialize;

use crate::access::rbac::{Permission, can};
use crate::crypto::{keys, unlock};
use crate::models::{CandidateAccount, OrgRole, User};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, thiserror::Error, Status)]
#[serde(rename_all = "snake_case")]
pub enum Denied {
    #[error("Sign in required.")]
    #[status(401)]
    SignIn,
    #[error("This page needs a different account type.")]
    #[status(403)]
    WrongAccount,
    #[error("Verify your email address before continuing.")]
    #[status(403)]
    VerificationRequired,
    #[error("No organisation membership.")]
    #[status(403)]
    NoMembership,
    #[error("Account belongs to multiple organisations; contact support.")]
    #[status(403)]
    AmbiguousMembership,
    #[error("Your role does not allow this action.")]
    #[status(403)]
    PermissionDenied,
    #[error("This account has been deleted.")]
    #[status(403)]
    AccountDeleted,
    #[error("Encryption enrollment is required.")]
    #[status(423)]
    EnrollmentRequired,
    #[error("Unlock the encryption key before continuing.")]
    #[status(423)]
    Locked,
}

impl Denied {
    /// Where a page visit goes instead of an error: the step that fixes the state.
    pub fn redirect_for(self, path: &str) -> Option<String> {
        let back = urlencode(path);
        match self {
            Self::SignIn => Some(format!("/sign-in?next={back}")),
            Self::VerificationRequired => Some("/verify-email".into()),
            Self::NoMembership => Some("/onboarding".into()),
            Self::AccountDeleted => Some("/account-deleted".into()),
            Self::EnrollmentRequired => Some("/vault/enroll".into()),
            Self::Locked => Some(format!("/vault/unlock?next={back}")),
            Self::WrongAccount | Self::AmbiguousMembership | Self::PermissionDenied => None,
        }
    }
}

fn urlencode(path: &str) -> String {
    url::form_urlencoded::byte_serialize(path.as_bytes()).collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct OrgContext {
    pub user_id: String,
    pub user_email: String,
    pub user_name: String,
    pub org_id: Uuid,
    pub org_slug: String,
    pub org_name: String,
    pub role: OrgRole,
}

impl OrgContext {
    pub fn can(&self, permission: Permission) -> bool {
        can(self.role, permission)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CandidateContext {
    pub user_id: String,
    pub user_email: String,
    pub user_name: String,
    pub candidate_account_id: Uuid,
}

#[derive(Clone)]
pub struct UnlockedVault {
    pub crk: Vec<u8>,
    pub vault_key_id: Uuid,
    pub vault_version: i32,
}

/// Resolves the signed-in organisation user and their single membership.
pub async fn resolve_org_user(user: Option<&User>, permission: Option<Permission>) -> Result<OrgContext, Denied> {
    let user = user.ok_or(Denied::SignIn)?;
    if !user.is_org() {
        return Err(Denied::WrongAccount);
    }
    // Org accounts must verify first: org creation and invitations trust the address...
    if !user.email_verified {
        return Err(Denied::VerificationRequired);
    }

    let user_id = &user.id;
    let rows = db::query!(
        "SELECT m.org_id, m.role, o.slug, o.name FROM memberships m JOIN organisations o ON o.id = m.org_id WHERE m.user_id = {user_id}"
    )
    .select()
    .await
    .map_err(|_| Denied::NoMembership)?;

    // Single-org invariant: more than one membership has no active-org selector, so fail closed...
    let row = match rows.as_slice() {
        [] => return Err(Denied::NoMembership),
        [row] => row,
        _ => return Err(Denied::AmbiguousMembership),
    };
    let role: String = row.try_get("role").map_err(|_| Denied::NoMembership)?;
    let role: OrgRole = serde_json::from_value(serde_json::Value::String(role)).map_err(|_| Denied::NoMembership)?;

    if permission.is_some_and(|permission| !can(role, permission)) {
        return Err(Denied::PermissionDenied);
    }

    Ok(OrgContext {
        user_id: user.id.clone(),
        user_email: user.email.clone(),
        user_name: user.name.clone(),
        org_id: row.try_get("org_id").map_err(|_| Denied::NoMembership)?,
        org_slug: row.try_get("slug").map_err(|_| Denied::NoMembership)?,
        org_name: row.try_get("name").map_err(|_| Denied::NoMembership)?,
        role,
    })
}

/// Resolves the signed-in job seeker, creating their candidate account on first access.
pub async fn require_candidate(user: Option<&User>) -> laravel::Result<CandidateContext> {
    let user = user.ok_or(Denied::SignIn)?;
    if user.is_org() {
        return Err(Denied::WrongAccount.into());
    }
    if user.is_erased() {
        return Err(Denied::AccountDeleted.into());
    }

    let user_id = &user.id;
    db::query!("INSERT INTO candidate_accounts (user_id) VALUES ({user_id}) ON CONFLICT (user_id) DO NOTHING")
        .insert()
        .await?;
    let account = CandidateAccount::query()
        .filter(CandidateAccount::user_id.eq(user_id.as_str()))
        .first()
        .await?
        .ok_or_else(|| laravel::Error::msg("Candidate account could not be created."))?;

    Ok(CandidateContext {
        user_id: user.id.clone(),
        user_email: user.email.clone(),
        user_name: user.name.clone(),
        candidate_account_id: account.id,
    })
}

async fn enrolled(owner_type: &str, owner_id: Uuid) -> laravel::Result<crate::models::VaultKey> {
    keys::active_vault(owner_type, owner_id)
        .await?
        .ok_or_else(|| Denied::EnrollmentRequired.into())
}

async fn unlocked(owner_type: &str, owner_id: Uuid) -> laravel::Result<UnlockedVault> {
    let vault = enrolled(owner_type, owner_id).await?;
    let crk = unlock::read_unlocked_customer_key(owner_type, owner_id)
        .await?
        .ok_or(Denied::Locked)?;

    Ok(UnlockedVault {
        crk,
        vault_key_id: vault.id,
        vault_version: vault.version,
    })
}

pub async fn require_org(user: Option<&User>, permission: Option<Permission>) -> laravel::Result<OrgContext> {
    Ok(resolve_org_user(user, permission).await?)
}

/// Every workspace action needs enrolment; revocation and deletion stop here so they stay
/// possible while locked.
pub async fn require_enrolled_org(user: Option<&User>, permission: Option<Permission>) -> laravel::Result<OrgContext> {
    let ctx = require_org(user, permission).await?;
    enrolled("organisation", ctx.org_id).await?;
    Ok(ctx)
}

/// Reading or writing protected data, or issuing a capability, needs this session's unlock.
pub async fn require_unlocked_org(
    user: Option<&User>,
    permission: Option<Permission>,
) -> laravel::Result<(OrgContext, UnlockedVault)> {
    let ctx = require_org(user, permission).await?;
    let vault = unlocked("organisation", ctx.org_id).await?;
    Ok((ctx, vault))
}

pub async fn require_enrolled_candidate(user: Option<&User>) -> laravel::Result<CandidateContext> {
    let ctx = require_candidate(user).await?;
    enrolled("candidate", ctx.candidate_account_id).await?;
    Ok(ctx)
}

pub async fn require_unlocked_candidate(user: Option<&User>) -> laravel::Result<(CandidateContext, UnlockedVault)> {
    let ctx = require_candidate(user).await?;
    let vault = unlocked("candidate", ctx.candidate_account_id).await?;
    Ok((ctx, vault))
}

/// Recent sign-in for sensitive key operations such as rotation and cancellation.
pub fn session_is_fresh(signed_in_at: Option<i64>, max_age_secs: i64) -> bool {
    let now = laravel::now().timestamp().as_second();
    signed_in_at.is_some_and(|at| now - at <= max_age_secs)
}

pub async fn org_membership_role(org_id: Uuid, user_id: &str) -> laravel::Result<OrgRole> {
    crate::models::Membership::query()
        .filter(crate::models::Membership::org_id.eq(org_id) & crate::models::Membership::user_id.eq(user_id))
        .first()
        .await?
        .map(|membership| membership.role)
        .ok_or_else(|| laravel::abort_with(403, "Not a member of this organisation."))
}
