//! Platform backup settings. A backup is a dump of every tenant, so only the platform
//! organisation's owner may choose its destination or receive its key.

use laravel::inertia;
use laravel::prelude::*;

use crate::access::guards::{self, OrgContext};
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::backups::{self, ConfigInput};
use crate::domain::organisations::platform_organisation_id;
use crate::http::RequestMeta;
use crate::models::{ActorType, OrgRole, User};

async fn platform_owner(user: &User) -> laravel::Result<OrgContext> {
    let (ctx, _) = guards::require_unlocked_org(Some(user), Some(Permission::OrgManage)).await?;
    if ctx.role != OrgRole::Owner {
        return Err(laravel::abort_with(
            403,
            "Only an organisation owner can configure backups.",
        ));
    }
    if platform_organisation_id().await? != Some(ctx.org_id) {
        return Err(laravel::abort_with(
            403,
            "Backups are managed by the platform organisation's owner.",
        ));
    }
    Ok(ctx)
}

#[laravel::input]
#[validate(authenticated)]
pub struct BackupSettings {
    pub enabled: Option<String>,
    #[validate(required, min_value(0), max_value(23))]
    pub hour_utc: i32,
    #[validate(required, min_value(1), max_value(90))]
    pub retain_count: i32,
    #[validate(required, max_length(64))]
    pub r2_account_id: String,
    #[validate(required, max_length(63))]
    pub r2_bucket: String,
    #[validate(required, max_length(128))]
    pub r2_access_key_id: String,
    #[validate(max_length(256))]
    pub r2_secret_access_key: Option<String>,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<BackupSettings>,
) -> laravel::Result<Redirect> {
    let ctx = platform_owner(&user).await?;
    let revealed = backups::save_config(
        ConfigInput {
            enabled: form.enabled.is_some(),
            hour_utc: form.hour_utc,
            retain_count: form.retain_count,
            r2_account_id: form.r2_account_id.trim().to_owned(),
            r2_bucket: form.r2_bucket.trim().to_owned(),
            r2_access_key_id: form.r2_access_key_id.trim().to_owned(),
            r2_secret: form
                .r2_secret_access_key
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty()),
        },
        &ctx.user_id,
    )
    .await?;
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            "backup.configured",
            "backup_config",
            Some("platform"),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await?;

    if let Some(key) = revealed {
        inertia::flash("backupKey", key)?;
    }
    inertia::flash("toast", "Backup settings saved.")?;
    Ok(Redirect::back())
}

pub async fn store(Authenticated(user): Authenticated<User>) -> laravel::Result<Redirect> {
    platform_owner(&user).await?;
    backups::run("manual").await?;
    inertia::flash("toast", "Encrypted backup uploaded to R2.")?;
    Ok(Redirect::back())
}
