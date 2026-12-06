//! API keys. The plaintext is shown once; only its SHA-256 hash and a display prefix are stored,
//! with a delegation of the owner's customer key wrapped under the key itself. Each request is
//! still held to the creator's live role and membership.

use laravel::db::{self, Json};
use laravel::rate_limit::{self, Limit};
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::access::guards::{CandidateContext, OrgContext};
use crate::access::rbac::Permission;
use crate::api::scopes;
use crate::audit::{self, Entry};
use crate::crypto::keys::{self, generate_opaque_token, sha256_hex};
use crate::crypto::vault::{self, open_credential_wrap, verifier_matches};
use crate::http::RequestMeta;
use crate::models::{ActorType, OrgRole};

pub const PREFIX: &str = "rv_";
pub const INVALID: &str = "Invalid, expired, or revoked API key. Create a new key in Recruvault and update the client.";

fn now() -> Timestamp {
    laravel::now().into()
}

fn unauthorised(message: &str) -> laravel::Error {
    laravel::abort_with(401, message)
}

fn forbidden(message: impl Into<String>) -> laravel::Error {
    laravel::abort_with(403, message)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Organisation,
    Candidate,
}

pub struct Issued {
    pub id: Uuid,
    pub key: String,
}

/// Mints key material: explicit scopes (no default, no legacy), an expiry, and a delegation of
/// the unlocked customer key.
fn material(
    requested: &[String],
    allowed: &[&str],
    ttl_days: i64,
    crk: &[u8],
) -> laravel::Result<(String, Vec<String>, Timestamp, String)> {
    let scopes = scopes::parse_requested(requested, allowed).map_err(|e| laravel::abort_with(422, e))?;
    let expires_at = scopes::expiry(ttl_days, now())
        .ok_or_else(|| laravel::abort_with(422, "Choose an expiry between 1 and 365 days."))?;
    let (token, _) = generate_opaque_token();
    let key = format!("{PREFIX}{token}");
    let wrapped = vault::wrap_for_credential(&key, crk).map_err(|e| laravel::Error::msg(e.0))?;
    Ok((key, scopes, expires_at, wrapped))
}

/// Counts and inserts under an advisory lock per owner, so concurrent requests can't both pass the
/// cap. Rotation revokes the old key in the same transaction.
#[allow(clippy::too_many_arguments)]
pub async fn issue(
    owner: Owner,
    owner_id: Uuid,
    user_id: &str,
    name: &str,
    requested: &[String],
    ttl_days: i64,
    crk: &[u8],
    vault_key_id: Uuid,
    rotate_from: Option<Uuid>,
) -> laravel::Result<Issued> {
    let allowed: &[&str] = if owner == Owner::Organisation {
        &scopes::ORG
    } else {
        &scopes::CANDIDATE
    };
    let (key, scopes, expires_at, wrapped) = material(requested, allowed, ttl_days, crk)?;
    let (hash, prefix, scopes) = (sha256_hex(&key), key.chars().take(11).collect::<String>(), Json(scopes));
    let name = name.trim();
    if name.is_empty() {
        return Err(laravel::abort_with(422, "Give the key a name."));
    }

    let id = db::transaction(async |_| {
        let at = now();
        let lock = format!("api-keys:{}:{owner_id}", if owner == Owner::Organisation { "org" } else { "candidate" });
        db::query!("SELECT pg_advisory_xact_lock(hashtext({lock}))").statement().await?;

        let (mine, all) = match owner {
            Owner::Organisation => {
                let row = db::query!(
                    "SELECT count(*) FILTER (WHERE user_id = {user_id}) AS mine, count(*) AS total FROM api_keys
                     WHERE org_id = {owner_id} AND revoked_at IS NULL AND expires_at > {at} AND ({rotate_from}::uuid IS NULL OR id <> {rotate_from})"
                )
                .select_one()
                .await?
                .expect("aggregate");
                (row.try_get::<i64>("mine")?, row.try_get::<i64>("total")?)
            }
            Owner::Candidate => {
                let mine = db::query!(
                    "SELECT count(*) FROM candidate_api_keys
                     WHERE candidate_account_id = {owner_id} AND revoked_at IS NULL AND expires_at > {at} AND ({rotate_from}::uuid IS NULL OR id <> {rotate_from})"
                )
                .scalar::<i64>()
                .await?
                .unwrap_or(0);
                (mine, mine)
            }
        };
        if mine >= scopes::MAX_ACTIVE_KEYS {
            return Err(laravel::abort_with(422, "Revoke an existing key before creating another."));
        }
        if all >= scopes::MAX_ORG_ACTIVE_KEYS {
            return Err(laravel::abort_with(422, "This organisation has reached its active API key limit. Revoke unused keys first."));
        }

        if let Some(old) = rotate_from {
            let revoked = match owner {
                Owner::Organisation => {
                    db::query!("UPDATE api_keys SET revoked_at = {at} WHERE id = {old} AND org_id = {owner_id} AND user_id = {user_id} AND revoked_at IS NULL")
                        .update()
                        .await?
                }
                Owner::Candidate => {
                    db::query!("UPDATE candidate_api_keys SET revoked_at = {at} WHERE id = {old} AND candidate_account_id = {owner_id} AND revoked_at IS NULL")
                        .update()
                        .await?
                }
            };
            if revoked == 0 {
                return Err(laravel::abort_with(404, "Key not found or already revoked."));
            }
        }

        let id = match owner {
            Owner::Organisation => db::query!(
                "INSERT INTO api_keys (org_id, user_id, name, key_hash, prefix, scopes, expires_at, vault_key_id, wrapped_vault_key)
                 VALUES ({owner_id}, {user_id}, {name}, {hash}, {prefix}, {scopes}, {expires_at}, {vault_key_id}, {wrapped}) RETURNING id"
            )
            .scalar::<Uuid>()
            .await?,
            Owner::Candidate => db::query!(
                "INSERT INTO candidate_api_keys (candidate_account_id, name, key_hash, prefix, scopes, expires_at, vault_key_id, wrapped_vault_key)
                 VALUES ({owner_id}, {name}, {hash}, {prefix}, {scopes}, {expires_at}, {vault_key_id}, {wrapped}) RETURNING id"
            )
            .scalar::<Uuid>()
            .await?,
        };
        Ok(id.expect("inserted key"))
    })
    .await?;

    Ok(Issued { id, key })
}

pub async fn existing(
    owner: Owner,
    owner_id: Uuid,
    user_id: &str,
    key_id: Uuid,
) -> laravel::Result<(String, Vec<String>)> {
    let row = match owner {
        Owner::Organisation => {
            db::query!("SELECT name, scopes FROM api_keys WHERE id = {key_id} AND org_id = {owner_id} AND user_id = {user_id} AND revoked_at IS NULL")
                .select_one()
                .await?
        }
        Owner::Candidate => {
            db::query!("SELECT name, scopes FROM candidate_api_keys WHERE id = {key_id} AND candidate_account_id = {owner_id} AND revoked_at IS NULL")
                .select_one()
                .await?
        }
    }
    .ok_or_else(|| laravel::abort_with(404, "Key not found."))?;

    Ok((row.try_get("name")?, row.try_get::<Json<Vec<String>>>("scopes")?.0))
}

/// Owners and admins may revoke any key in the organisation; others only their own.
pub async fn revoke_org_key(ctx: &OrgContext, key_id: Uuid) -> laravel::Result<()> {
    let (org_id, user_id, at) = (ctx.org_id, &ctx.user_id, now());
    let any = matches!(ctx.role, OrgRole::Owner | OrgRole::Admin);
    let revoked = db::query!(
        "UPDATE api_keys SET revoked_at = {at} WHERE id = {key_id} AND org_id = {org_id} AND ({any} OR user_id = {user_id})"
    )
    .update()
    .await?;
    if revoked == 0 {
        return Err(laravel::abort_with(404, "Key not found."));
    }
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(user_id),
            "api_key.revoked",
            "api_key",
            Some(&key_id.to_string()),
        )
        .org(org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

pub async fn revoke_candidate_key(ctx: &CandidateContext, key_id: Uuid) -> laravel::Result<()> {
    let (owner, at) = (ctx.candidate_account_id, now());
    let revoked = db::query!(
        "UPDATE candidate_api_keys SET revoked_at = {at} WHERE id = {key_id} AND candidate_account_id = {owner}"
    )
    .update()
    .await?;
    if revoked == 0 {
        return Err(laravel::abort_with(404, "Key not found."));
    }
    let actor = owner.to_string();
    audit::record(
        Entry::new(
            ActorType::Candidate,
            Some(&actor),
            "candidate_api_key.revoked",
            "candidate_api_key",
            Some(&key_id.to_string()),
        )
        .meta(&RequestMeta::current()),
    )
    .await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeySummary {
    pub id: Uuid,
    pub name: String,
    pub prefix: String,
    pub scopes: Vec<String>,
    pub expires_at: Option<Timestamp>,
    pub last_used_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub mine: bool,
}

pub async fn list(owner: Owner, owner_id: Uuid, user_id: &str) -> laravel::Result<Vec<KeySummary>> {
    let rows = match owner {
        Owner::Organisation => db::query!(
            "SELECT id, name, prefix, scopes, expires_at, last_used_at, created_at, user_id = {user_id} AS mine FROM api_keys
             WHERE org_id = {owner_id} AND revoked_at IS NULL ORDER BY created_at DESC"
        )
        .select()
        .await?,
        Owner::Candidate => db::query!(
            "SELECT id, name, prefix, scopes, expires_at, last_used_at, created_at, true AS mine FROM candidate_api_keys
             WHERE candidate_account_id = {owner_id} AND revoked_at IS NULL ORDER BY created_at DESC"
        )
        .select()
        .await?,
    };

    rows.iter()
        .map(|r| {
            Ok(KeySummary {
                id: r.try_get("id")?,
                name: r.try_get("name")?,
                prefix: r.try_get("prefix")?,
                scopes: r.try_get::<Json<Vec<String>>>("scopes")?.0,
                expires_at: r.try_get("expires_at")?,
                last_used_at: r.try_get("last_used_at")?,
                created_at: r.try_get("created_at")?,
                mine: r.try_get("mine")?,
            })
        })
        .collect()
}

// --- Authenticating requests --------------------------------------------------------------

/// A caller authenticated by API key, with the customer key its delegation unwraps.
pub struct KeyCaller {
    pub key_id: Uuid,
    pub crk: Vec<u8>,
    pub scopes: Vec<String>,
}

/// A presented credential is never ignored in favour of a session cookie.
pub fn bearer(header: Option<&str>) -> laravel::Result<Option<String>> {
    let Some(header) = header else { return Ok(None) };
    let token = header
        .strip_prefix("Bearer ")
        .or_else(|| header.strip_prefix("bearer "))
        .map(str::trim);
    match token {
        Some(token) if token.starts_with(PREFIX) => Ok(Some(token.to_owned())),
        _ => Err(unauthorised(INVALID)),
    }
}

/// Request budgets per key, principal, tenant, client address and route, all in the shared cache
/// so every instance draws from the same windows.
pub async fn enforce_budget(
    key_id: Option<Uuid>,
    principal: &str,
    tenant: Option<Uuid>,
    scope: &str,
) -> laravel::Result<()> {
    let route = scopes::route_budget(scope);
    let ip = RequestMeta::current().ip_or_marker();
    let subject = key_id.map(|id| id.to_string()).unwrap_or_else(|| principal.to_owned());

    rate_limit::attempt(&format!("api-route:{subject}:{scope}"), Limit::per_minute(route)).await??;
    rate_limit::attempt(&format!("api-ip:{ip}:{scope}"), Limit::per_minute(route * 2)).await??;
    rate_limit::attempt(
        &format!("api-principal:{principal}"),
        Limit::per_minute(scopes::PRINCIPAL_BUDGET),
    )
    .await??;
    if let Some(key_id) = key_id {
        rate_limit::attempt(&format!("api-key:{key_id}"), Limit::per_minute(scopes::KEY_BUDGET)).await??;
    }
    if let Some(tenant) = tenant {
        rate_limit::attempt(
            &format!("api-tenant:{tenant}"),
            Limit::per_minute(scopes::TENANT_BUDGET),
        )
        .await??;
    }
    Ok(())
}

/// Keys minted before encryption enrolment carry no delegation and aren't upgraded.
async fn open_delegation(
    owner_type: &str,
    owner_id: Uuid,
    token: &str,
    wrapped: Option<String>,
    scopes: &[String],
) -> laravel::Result<Vec<u8>> {
    let vault_key = keys::active_vault(owner_type, owner_id)
        .await?
        .filter(|v| v.private_key_wrapped.is_some())
        .ok_or_else(|| forbidden("Encryption enrollment is required."))?;
    let Some(wrapped) = wrapped else {
        return Err(forbidden(if scopes.iter().any(|s| s == scopes::LEGACY_SCOPE) {
            "This legacy API key must be replaced. Create a new scoped key in Recruvault."
        } else {
            "This API key was issued before encryption enrollment. Create a new key."
        }));
    };
    let crk = open_credential_wrap(token, &wrapped).map_err(|_| unauthorised(INVALID))?;
    if !verifier_matches(&crk, owner_type, &owner_id.to_string(), &vault_key.verifier) {
        return Err(unauthorised(INVALID));
    }
    Ok(crk)
}

async fn audit_use(
    org_id: Option<Uuid>,
    actor: ActorType,
    actor_id: &str,
    key_id: Uuid,
    scope: &str,
) -> laravel::Result<()> {
    if !scopes::AUDITED.contains(&scope) {
        return Ok(());
    }
    let target = if actor == ActorType::OrgUser {
        "api_key"
    } else {
        "candidate_api_key"
    };
    let mut entry = Entry::new(
        actor,
        Some(actor_id),
        &format!("api.{scope}"),
        target,
        Some(&key_id.to_string()),
    )
    .meta(&RequestMeta::current());
    entry.org_id = org_id;
    audit::record(entry).await
}

/// An organisation caller by API key, held to the creator's live membership and role. Removing
/// the member stops their keys before they're revoked.
pub async fn org_caller(
    token: &str,
    permission: Option<Permission>,
    scope: &str,
) -> laravel::Result<(OrgContext, KeyCaller)> {
    let hash = sha256_hex(token);
    let row = db::query!(
        "SELECT k.id, k.org_id, k.user_id, k.scopes, k.expires_at, k.wrapped_vault_key, m.role, o.slug, o.name AS org_name,
                u.email, u.name AS user_name, u.email_verified, u.erased_at IS NOT NULL AS erased, u.account_type
         FROM api_keys k
         JOIN memberships m ON m.user_id = k.user_id AND m.org_id = k.org_id
         JOIN organisations o ON o.id = k.org_id JOIN \"user\" u ON u.id = k.user_id
         WHERE k.key_hash = {hash} AND k.revoked_at IS NULL"
    )
    .select_one()
    .await?
    .ok_or_else(|| unauthorised(INVALID))?;

    if row.try_get::<bool>("erased")?
        || row.try_get::<String>("account_type")? != "org"
        || scopes::is_expired(row.try_get("expires_at")?, now())
    {
        return Err(unauthorised(INVALID));
    }
    if !row.try_get::<bool>("email_verified")? {
        return Err(forbidden("Verify your email address before continuing."));
    }
    let granted = row.try_get::<Json<Vec<String>>>("scopes")?.0;
    if !scopes::allows(&granted, scope) {
        return Err(forbidden(format!(
            "This API key does not include the required scope ({scope})."
        )));
    }

    let role: OrgRole = serde_json::from_value(serde_json::Value::String(row.try_get("role")?))?;
    let ctx = OrgContext {
        user_id: row.try_get("user_id")?,
        user_email: row.try_get("email")?,
        user_name: row.try_get("user_name")?,
        org_id: row.try_get("org_id")?,
        org_slug: row.try_get("slug")?,
        org_name: row.try_get("org_name")?,
        role,
    };
    if permission.is_some_and(|p| !ctx.can(p)) {
        return Err(forbidden(format!(
            "Your role does not allow this action ({}).",
            permission.map(Permission::name).unwrap_or_default()
        )));
    }

    let key_id: Uuid = row.try_get("id")?;
    enforce_budget(Some(key_id), &ctx.user_id, Some(ctx.org_id), scope).await?;
    let crk = open_delegation(
        "organisation",
        ctx.org_id,
        token,
        row.try_get("wrapped_vault_key")?,
        &granted,
    )
    .await?;

    let at = now();
    db::query!("UPDATE api_keys SET last_used_at = {at} WHERE id = {key_id}")
        .update()
        .await?;
    audit_use(Some(ctx.org_id), ActorType::OrgUser, &ctx.user_id, key_id, scope).await?;

    Ok((
        ctx,
        KeyCaller {
            key_id,
            crk,
            scopes: granted,
        },
    ))
}

pub async fn candidate_caller(token: &str, scope: &str) -> laravel::Result<(CandidateContext, KeyCaller)> {
    let hash = sha256_hex(token);
    let row = db::query!(
        "SELECT k.id, k.candidate_account_id, k.scopes, k.expires_at, k.wrapped_vault_key, c.user_id, u.email, u.name,
                u.email_verified, u.erased_at IS NOT NULL AS erased, u.account_type
         FROM candidate_api_keys k JOIN candidate_accounts c ON c.id = k.candidate_account_id JOIN \"user\" u ON u.id = c.user_id
         WHERE k.key_hash = {hash} AND k.revoked_at IS NULL"
    )
    .select_one()
    .await?
    .ok_or_else(|| unauthorised(INVALID))?;

    if row.try_get::<bool>("erased")?
        || row.try_get::<String>("account_type")? == "org"
        || scopes::is_expired(row.try_get("expires_at")?, now())
    {
        return Err(unauthorised(INVALID));
    }
    if !row.try_get::<bool>("email_verified")? {
        return Err(forbidden("Verify your email address before continuing."));
    }
    let granted = row.try_get::<Json<Vec<String>>>("scopes")?.0;
    if !scopes::allows(&granted, scope) {
        return Err(forbidden(format!(
            "This API key does not include the required scope ({scope})."
        )));
    }

    let ctx = CandidateContext {
        user_id: row.try_get("user_id")?,
        user_email: row.try_get("email")?,
        user_name: row.try_get("name")?,
        candidate_account_id: row.try_get("candidate_account_id")?,
    };
    let key_id: Uuid = row.try_get("id")?;
    enforce_budget(Some(key_id), &ctx.user_id, None, scope).await?;
    let crk = open_delegation(
        "candidate",
        ctx.candidate_account_id,
        token,
        row.try_get("wrapped_vault_key")?,
        &granted,
    )
    .await?;

    let at = now();
    db::query!("UPDATE candidate_api_keys SET last_used_at = {at} WHERE id = {key_id}")
        .update()
        .await?;
    let actor = ctx.candidate_account_id.to_string();
    audit_use(None, ActorType::Candidate, &actor, key_id, scope).await?;

    Ok((
        ctx,
        KeyCaller {
            key_id,
            crk,
            scopes: granted,
        },
    ))
}

pub fn recent_enough(signed_in_at: Option<i64>) -> bool {
    signed_in_at.is_some_and(|at| laravel::now().timestamp().as_second() - at <= scopes::RECENT_AUTH_SECS)
}
