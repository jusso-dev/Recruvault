use laravel::auth::Auth;
use laravel::cookie::Cookie;
use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Deserialize;

use crate::access::guards::{self, Denied, session_is_fresh};
use crate::audit::{self, Entry};
use crate::crypto::enrollment::{KeyFields, KeyForm, read_enrollment_key, read_unlock_key};
use crate::crypto::keys::{self, NewVault};
use crate::crypto::rotation::{self, RotationInput, VaultOwner};
use crate::crypto::unlock;
use crate::crypto::vault::verifier_matches;
use crate::http::RequestMeta;
use crate::http::handlers::sessions::safe_next_path;
use crate::models::{ActorType, Membership, OrgRole, User};

const SIGNED_IN_AT: &str = "auth.signed_in_at";
const FRESH_SECS: i64 = 15 * 60;

/// Whose vault the signed-in user acts on: their organisation's or their own career record.
pub struct Owner {
    pub user: User,
    pub owner_type: &'static str,
    pub owner_id: Uuid,
    pub role: OrgRole,
    pub org_id: Option<Uuid>,
    pub home: &'static str,
}

impl Owner {
    pub fn vault(&self) -> VaultOwner<'_> {
        VaultOwner {
            owner_type: self.owner_type,
            owner_id: self.owner_id,
        }
    }

    fn actor(&self) -> ActorType {
        if self.org_id.is_some() {
            ActorType::OrgUser
        } else {
            ActorType::Candidate
        }
    }

    /// Metadata only: never the key, passphrase, or wrapped material.
    pub async fn audit(&self, action: &str, target_id: Uuid) -> laravel::Result<()> {
        let mut entry = Entry::new(
            self.actor(),
            Some(&self.user.id),
            action,
            "vault_key",
            Some(&target_id.to_string()),
        )
        .meta(&RequestMeta::current());
        entry.org_id = self.org_id;
        audit::record(entry).await
    }
}

pub async fn owner_for(user: User) -> laravel::Result<Owner> {
    if user.is_org() {
        let membership = Membership::query()
            .filter(Membership::user_id.eq(user.id.as_str()))
            .first()
            .await?
            .ok_or_else(|| laravel::abort_with(409, "Create an organisation before saving an encryption key."))?;

        return Ok(Owner {
            user,
            owner_type: "organisation",
            owner_id: membership.org_id,
            role: membership.role,
            org_id: Some(membership.org_id),
            home: "/dashboard",
        });
    }

    let candidate = guards::require_candidate(Some(&user)).await?;
    Ok(Owner {
        user,
        owner_type: "candidate",
        owner_id: candidate.candidate_account_id,
        role: OrgRole::Owner,
        org_id: None,
        home: "/overview",
    })
}

/// Records when this session signed in, for the fresh-sign-in check on rotation.
pub fn mark_signed_in(session: &Session) {
    session.put(SIGNED_IN_AT, laravel::now().timestamp().as_second());
}

async fn session_expiry() -> Timestamp {
    let minutes = laravel::config().session.lifetime.as_secs() as i64 / 60;
    let now: Timestamp = laravel::now().into();
    now.checked_add(laravel::time::SignedDuration::from_mins(minutes.max(1)))
        .unwrap_or(now)
}

fn with_cookie(redirect: Redirect, cookie: Option<Cookie>) -> Redirect {
    match cookie {
        Some(cookie) => redirect.with_cookie(cookie),
        None => redirect,
    }
}

/// Best effort: move a bounded number of legacy `LOCAL_KEK` keys under the customer key.
async fn migrate_some(owner: &Owner, crk: &[u8]) {
    if let Err(error) = rotation::migrate_legacy(owner.vault(), crk, 5).await {
        tracing::warn!(owner_type = owner.owner_type, %error, "legacy key migration deferred");
    }
}

#[laravel::query]
pub struct NextQuery {
    pub next: Option<String>,
}

pub async fn enroll_page(Authenticated(user): Authenticated<User>) -> laravel::Result<Response> {
    let owner = match owner_for(user).await {
        Ok(owner) => owner,
        Err(_) => return Ok(Redirect::to("/onboarding").into_response()),
    };
    if owner.org_id.is_some() && owner.role != OrgRole::Owner {
        return Ok(Redirect::to("/vault/waiting").into_response());
    }
    if keys::active_vault(owner.owner_type, owner.owner_id).await?.is_some() {
        return Ok(Redirect::to("/vault/unlock").into_response());
    }

    Ok(inertia::render("vault/Enroll", props! { next => owner.home }).into_response())
}

pub async fn enroll(
    Authenticated(user): Authenticated<User>,
    Json(body): Json<serde_json::Value>,
) -> laravel::Result<Redirect> {
    let form: KeyForm = crate::http::decode(body)?;
    let owner = owner_for(user).await?;
    if owner.org_id.is_some() && owner.role != OrgRole::Owner {
        return Err(laravel::abort_with(
            403,
            "Only the organisation owner can create the encryption key.",
        ));
    }
    if keys::active_vault(owner.owner_type, owner.owner_id).await?.is_some() {
        return Err(laravel::abort_with(
            409,
            "An encryption key is already enrolled. Unlock it instead.",
        ));
    }
    let material = read_enrollment_key(&form).map_err(|error| laravel::abort_with(422, error))?;

    let inserted = db::transaction(async |_| {
        keys::lock_vault_owner(owner.owner_type, owner.owner_id).await?;
        keys::insert_vault_key(NewVault {
            kdf: material.kdf,
            kdf_salt: material.kdf_salt.as_deref(),
            kdf_params: material.kdf_params,
            ..NewVault::active(owner.owner_type, owner.owner_id, &material.crk)
        })
        .await
    })
    .await;

    // A concurrent enrolment won the one-active-key index...
    let vault_key = match inserted {
        Err(error) if db::is_unique_violation(&error) => {
            return Err(laravel::abort_with(
                409,
                "An encryption key is already enrolled. Unlock it instead.",
            ));
        }
        other => other?,
    };

    let cookie = unlock::establish(vault_key.id, &material.crk, session_expiry().await).await?;
    owner.audit("vault.enrolled", vault_key.id).await?;
    migrate_some(&owner, &material.crk).await;

    Ok(with_cookie(Redirect::to(owner.home), cookie))
}

pub async fn unlock_page(
    Authenticated(user): Authenticated<User>,
    Query(query): Query<NextQuery>,
) -> laravel::Result<Response> {
    let owner = match owner_for(user).await {
        Ok(owner) => owner,
        Err(_) => return Ok(Redirect::to("/onboarding").into_response()),
    };
    let Some(vault_key) = keys::active_vault(owner.owner_type, owner.owner_id).await? else {
        return Ok(Redirect::to("/vault/enroll").into_response());
    };
    let next = safe_next_path(query.next.as_deref()).unwrap_or_else(|| owner.home.to_owned());

    Ok(inertia::render(
        "vault/Unlock",
        props! { passphrase => vault_key.kdf.as_deref() == Some("scrypt"), next => next },
    )
    .into_response())
}

#[derive(Deserialize)]
pub struct UnlockForm {
    #[serde(flatten)]
    pub key: KeyForm,
    pub next: Option<String>,
}

/// Ten attempts per user per fifteen minutes; failures are audited.
pub async fn unlock(
    Authenticated(user): Authenticated<User>,
    Json(body): Json<serde_json::Value>,
) -> laravel::Result<Redirect> {
    let form: UnlockForm = crate::http::decode(body)?;
    let owner = owner_for(user).await?;
    rate_limit::attempt(&format!("vault-unlock:{}", owner.user.id), Limit::per(10, 15.minutes())).await??;

    let vault_key = keys::active_vault(owner.owner_type, owner.owner_id)
        .await?
        .ok_or_else(|| laravel::abort_with(409, "Create an encryption key first."))?;

    let crk = read_unlock_key(&form.key, &vault_key, KeyFields::Unlock)
        .ok()
        .filter(|crk| verifier_matches(crk, owner.owner_type, &owner.owner_id.to_string(), &vault_key.verifier));
    let Some(crk) = crk else {
        owner.audit("vault.unlock_failed", vault_key.id).await?;
        return Err(laravel::abort_with(422, "That encryption key does not match."));
    };

    let cookie = unlock::establish(vault_key.id, &crk, session_expiry().await).await?;
    owner.audit("vault.unlocked", vault_key.id).await?;
    migrate_some(&owner, &crk).await;

    let next = safe_next_path(form.next.as_deref()).unwrap_or_else(|| owner.home.to_owned());
    Ok(with_cookie(Redirect::to(next), cookie))
}

pub async fn waiting() -> Page {
    inertia::render("vault/Waiting", props! {})
}

/// Rotation and cancellation: owner role, a sign-in in the last 15 minutes, and a retry budget.
async fn rotation_owner(user: User, session: &Session) -> laravel::Result<Owner> {
    let owner = owner_for(user).await?;
    if owner.role != OrgRole::Owner {
        return Err(laravel::abort_with(
            403,
            "Only the organisation owner can rotate the encryption key.",
        ));
    }
    if !session_is_fresh(session.get(SIGNED_IN_AT), FRESH_SECS) {
        return Err(laravel::abort_with(
            403,
            "Sign out and sign in again, then retry within 15 minutes.",
        ));
    }
    rate_limit::attempt(&format!("vault-rotate:{}", owner.user.id), Limit::per(5, 15.minutes())).await??;

    Ok(owner)
}

pub async fn rotate_page(Authenticated(user): Authenticated<User>) -> laravel::Result<Response> {
    let owner = owner_for(user).await?;
    let Some(vault_key) = keys::active_vault(owner.owner_type, owner.owner_id).await? else {
        return Ok(Redirect::to("/vault/enroll").into_response());
    };
    let status = rotation::status(owner.vault()).await?;
    let legacy = rotation::count_legacy(owner.vault()).await?;

    Ok(inertia::render(
        "vault/Rotate",
        props! {
            passphrase => vault_key.kdf.as_deref() == Some("scrypt"),
            status => status,
            canRotate => owner.role == OrgRole::Owner,
            legacy => legacy,
        },
    )
    .into_response())
}

#[derive(Deserialize)]
pub struct RotateForm {
    #[serde(flatten)]
    pub key: KeyForm,
}

pub async fn rotate(
    Authenticated(user): Authenticated<User>,
    session: Session,
    Json(body): Json<serde_json::Value>,
) -> laravel::Result<Redirect> {
    let form: RotateForm = crate::http::decode(body)?;
    let owner = rotation_owner(user, &session).await?;
    let vault_key = keys::active_vault(owner.owner_type, owner.owner_id)
        .await?
        .ok_or_else(|| laravel::abort_with(409, "Create an encryption key first."))?;
    let current =
        read_unlock_key(&form.key, &vault_key, KeyFields::Current).map_err(|error| laravel::abort_with(422, error))?;
    let replacement = read_enrollment_key(&form.key).map_err(|error| laravel::abort_with(422, error))?;

    owner.audit("vault.rotation_started", vault_key.id).await?;
    let input = RotationInput {
        old_crk: &current,
        new_crk: &replacement.crk,
        kdf: replacement.kdf,
        kdf_salt: replacement.kdf_salt.as_deref(),
        kdf_params: replacement.kdf_params,
    };
    let result = match rotation::rotate(owner.vault(), input, 200).await {
        Ok(result) => result,
        Err(error) => {
            owner.audit("vault.rotation_failed", vault_key.id).await?;
            return Err(error);
        }
    };

    if !result.completed {
        inertia::flash("toast", "Rotation is still running. Submit again to resume.")?;
        return Ok(Redirect::to("/vault/rotate"));
    }

    let active = keys::active_vault(owner.owner_type, owner.owner_id)
        .await?
        .ok_or_else(|| laravel::Error::msg("The encryption key could not be rotated."))?;
    let cookie = unlock::establish(active.id, &replacement.crk, session_expiry().await).await?;
    owner.audit("vault.rotation_completed", active.id).await?;

    // Integration keys bound to the retired key were revoked and need re-issuing...
    if result.revoked_api_keys > 0 {
        inertia::flash(
            "toast",
            format!(
                "Key rotated. {} API keys were revoked; issue new ones.",
                result.revoked_api_keys
            ),
        )?;
    } else {
        inertia::flash("toast", "Encryption key rotated.")?;
    }

    Ok(with_cookie(Redirect::to(owner.home), cookie))
}

pub async fn cancel_rotation(
    Authenticated(user): Authenticated<User>,
    session: Session,
    Json(body): Json<serde_json::Value>,
) -> laravel::Result<Redirect> {
    let form: RotateForm = crate::http::decode(body)?;
    let owner = rotation_owner(user, &session).await?;
    let vault_key = keys::active_vault(owner.owner_type, owner.owner_id)
        .await?
        .ok_or_else(|| laravel::abort_with(409, "Create an encryption key first."))?;
    let current = read_unlock_key(&form.key, &vault_key, KeyFields::Current)
        .ok()
        .filter(|crk| verifier_matches(crk, owner.owner_type, &owner.owner_id.to_string(), &vault_key.verifier))
        .ok_or_else(|| laravel::abort_with(422, "That encryption key does not match."))?;

    let (_, cancelled) = rotation::cancel(owner.vault(), &current).await?;
    if !cancelled {
        return Err(laravel::abort_with(409, "There is no rotation to cancel."));
    }
    owner.audit("vault.rotation_cancelled", vault_key.id).await?;
    inertia::flash("toast", "Rotation cancelled.")?;

    Ok(Redirect::to("/vault/rotate"))
}

/// Explicit owner action to finish moving legacy records under the customer key.
pub async fn migrate_legacy(Authenticated(user): Authenticated<User>) -> laravel::Result<Redirect> {
    let owner = owner_for(user).await?;
    if owner.role != OrgRole::Owner {
        return Err(laravel::abort_with(
            403,
            "Only the organisation owner can migrate records.",
        ));
    }
    let crk = unlock::read_unlocked_customer_key(owner.owner_type, owner.owner_id)
        .await?
        .ok_or(Denied::Locked)?;
    let (_, remaining) = rotation::migrate_legacy(owner.vault(), &crk, 1_000).await?;
    owner.audit("vault.legacy_migrated", owner.owner_id).await?;
    inertia::flash("toast", format!("{remaining} legacy records remain."))?;

    Ok(Redirect::back())
}

/// Signing out of the vault locks it for this session without signing out.
pub async fn lock(_auth: Auth<User>, session: Session) -> laravel::Result<Redirect> {
    unlock::forget_session(&session.id()).await?;
    Ok(Redirect::to("/vault/unlock"))
}
