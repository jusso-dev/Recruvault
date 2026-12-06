//! Encrypted platform backups to Cloudflare R2. The archive holds every table and stored object
//! as ciphertext under a backup key only the operator keeps; customer keys aren't in it, so
//! shredded records stay unreadable after a restore.

pub mod archive;
pub mod restore;

use aws_sdk_s3::Client;
use aws_sdk_s3::primitives::ByteStream;
use laravel::cache;
use laravel::db::{self, AnyConnection};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::audit::{self, Entry};
use crate::crypto::keys::{unwrap_legacy_dek, wrap_legacy_dek};
use crate::documents::storage;
use crate::models::ActorType;

/// Laravel's own operational tables: a restore target has its own after `migrate`, and cache
/// entries, queued jobs and sessions mean nothing in another environment.
pub const FRAMEWORK_TABLES: &[&str] = &[
    "migrations",
    "cache",
    "cache_locks",
    "jobs",
    "job_batches",
    "failed_jobs",
    "sessions",
];

fn now() -> Timestamp {
    laravel::now().into()
}

fn utc_day() -> String {
    now().strftime("%Y-%m-%d").to_string()
}

fn refuse(message: impl Into<String>) -> laravel::Error {
    laravel::abort_with(422, message)
}

/// R2's endpoint for the account. Outside production, `BACKUP_R2_ENDPOINT` points backups at an
/// S3-compatible emulator for testing; production always uses R2.
fn endpoint(account_id: &str) -> String {
    let r#override = std::env::var("BACKUP_R2_ENDPOINT").ok().filter(|v| !v.is_empty());
    match r#override {
        Some(url) if !laravel::config().app.env.is_production() => url,
        _ => format!("https://{account_id}.r2.cloudflarestorage.com"),
    }
}

async fn r2_client(account_id: &str, access_key_id: &str, secret: &str) -> Client {
    let credentials = aws_sdk_s3::config::Credentials::new(access_key_id, secret, None, None, "recruvault-backup");
    let config = aws_sdk_s3::config::Builder::new()
        .behavior_version(aws_sdk_s3::config::BehaviorVersion::latest())
        .region(aws_sdk_s3::config::Region::new("auto"))
        .endpoint_url(endpoint(account_id))
        .force_path_style(true)
        .credentials_provider(credentials)
        .build();
    Client::from_conf(config)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicConfig {
    pub enabled: bool,
    pub hour_utc: i32,
    pub retain_count: i32,
    pub r2_account_id: String,
    pub r2_bucket: String,
    pub r2_access_key_id: String,
    pub has_secret: bool,
    pub has_backup_key: bool,
}

pub async fn public_config() -> laravel::Result<Option<PublicConfig>> {
    let Some(row) = db::query!("SELECT * FROM backup_config WHERE id = 'platform'")
        .select_one()
        .await?
    else {
        return Ok(None);
    };
    Ok(Some(PublicConfig {
        enabled: row.try_get("enabled")?,
        hour_utc: row.try_get("hour_utc")?,
        retain_count: row.try_get("retain_count")?,
        r2_account_id: row.try_get("r2_account_id")?,
        r2_bucket: row.try_get("r2_bucket")?,
        r2_access_key_id: row.try_get("r2_access_key_id")?,
        has_secret: !row.try_get::<String>("r2_secret_wrapped")?.is_empty(),
        has_backup_key: !row.try_get::<String>("backup_key_wrapped")?.is_empty(),
    }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunView {
    pub id: Uuid,
    pub trigger: String,
    pub status: String,
    pub size_bytes: Option<i64>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    pub error: Option<String>,
}

pub async fn recent_runs(limit: i64) -> laravel::Result<Vec<RunView>> {
    db::query!("SELECT id, trigger, status, size_bytes, started_at, finished_at, error FROM backup_runs ORDER BY started_at DESC LIMIT {limit}")
        .select()
        .await?
        .iter()
        .map(|r| {
            Ok(RunView {
                id: r.try_get("id")?,
                trigger: r.try_get("trigger")?,
                status: r.try_get("status")?,
                size_bytes: r.try_get("size_bytes")?,
                started_at: r.try_get("started_at")?,
                finished_at: r.try_get("finished_at")?,
                error: r.try_get("error")?,
            })
        })
        .collect()
}

pub struct ConfigInput {
    pub enabled: bool,
    pub hour_utc: i32,
    pub retain_count: i32,
    pub r2_account_id: String,
    pub r2_bucket: String,
    pub r2_access_key_id: String,
    pub r2_secret: Option<String>,
}

fn validate(input: &ConfigInput, has_secret: bool) -> laravel::Result<()> {
    let alnum = |s: &str, min, max| (min..=max).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric());
    if !(0..=23).contains(&input.hour_utc) {
        return Err(refuse("Choose an hour from 0 to 23 UTC."));
    }
    if !(1..=90).contains(&input.retain_count) {
        return Err(refuse("Keep between 1 and 90 backups."));
    }
    if !alnum(&input.r2_account_id, 16, 64) {
        return Err(refuse("Enter the Cloudflare account id."));
    }
    let bucket = &input.r2_bucket;
    let bucket_ok = (3..=63).contains(&bucket.len())
        && bucket
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
        && !bucket.starts_with(['.', '-'])
        && !bucket.ends_with(['.', '-']);
    if !bucket_ok {
        return Err(refuse("Enter an R2 bucket name."));
    }
    if !alnum(&input.r2_access_key_id, 8, 128) {
        return Err(refuse("Enter the R2 access key id."));
    }
    match &input.r2_secret {
        None if !has_secret => Err(refuse("Enter the R2 secret access key.")),
        Some(secret) if secret.len() < 16 => Err(refuse("The R2 secret access key is too short.")),
        _ => Ok(()),
    }
}

/// Saves settings after proving R2 access. The first save generates the backup key and returns
/// it once; it's wrapped under the deployment key and never shown again.
pub async fn save_config(input: ConfigInput, updated_by: &str) -> laravel::Result<Option<String>> {
    let existing = db::query!("SELECT r2_secret_wrapped, backup_key_wrapped FROM backup_config WHERE id = 'platform'")
        .select_one()
        .await?;
    let stored_secret = existing
        .as_ref()
        .map(|r| r.try_get::<String>("r2_secret_wrapped"))
        .transpose()?;
    validate(&input, stored_secret.is_some())?;

    let secret = match (&input.r2_secret, &stored_secret) {
        (Some(secret), _) => secret.clone(),
        (None, Some(wrapped)) => String::from_utf8(unwrap_legacy_dek(wrapped)?)
            .map_err(|_| laravel::Error::msg("Stored R2 secret is unreadable."))?,
        (None, None) => return Err(refuse("Enter the R2 secret access key.")),
    };
    r2_client(&input.r2_account_id, &input.r2_access_key_id, &secret)
        .await
        .head_bucket()
        .bucket(&input.r2_bucket)
        .send()
        .await
        .map_err(|_| refuse("Recruvault could not reach that R2 bucket with those credentials."))?;

    let (wrapped_key, revealed) = match existing
        .as_ref()
        .map(|r| r.try_get::<String>("backup_key_wrapped"))
        .transpose()?
    {
        Some(wrapped) => (wrapped, None),
        None => {
            let key = archive::generate_key();
            (wrap_legacy_dek(&key)?, Some(archive::encode_key(&key)))
        }
    };

    let wrapped_secret = wrap_legacy_dek(secret.as_bytes())?;
    let (enabled, hour, retain, account, bucket, access, at) = (
        input.enabled,
        input.hour_utc,
        input.retain_count,
        &input.r2_account_id,
        &input.r2_bucket,
        &input.r2_access_key_id,
        now(),
    );
    db::query!(
        "INSERT INTO backup_config (id, enabled, hour_utc, retain_count, r2_account_id, r2_bucket, r2_access_key_id, r2_secret_wrapped, backup_key_wrapped, updated_by, updated_at)
         VALUES ('platform', {enabled}, {hour}, {retain}, {account}, {bucket}, {access}, {wrapped_secret}, {wrapped_key}, {updated_by}, {at})
         ON CONFLICT (id) DO UPDATE SET enabled = EXCLUDED.enabled, hour_utc = EXCLUDED.hour_utc, retain_count = EXCLUDED.retain_count,
           r2_account_id = EXCLUDED.r2_account_id, r2_bucket = EXCLUDED.r2_bucket, r2_access_key_id = EXCLUDED.r2_access_key_id,
           r2_secret_wrapped = EXCLUDED.r2_secret_wrapped, backup_key_wrapped = EXCLUDED.backup_key_wrapped,
           updated_by = EXCLUDED.updated_by, updated_at = EXCLUDED.updated_at"
    )
    .insert()
    .await?;

    Ok(revealed)
}

/// Every public table as one consistent snapshot. Rows are serialised by PostgreSQL's `to_jsonb`;
/// timestamps become `{"$date": ...}` like the TypeScript dump wrote, so either app restores the
/// other's archives. The schema has no `bytea` columns, so nothing else needs tagging.
pub async fn dump_tables() -> laravel::Result<Vec<(String, Vec<Map<String, Value>>)>> {
    let connection: AnyConnection = db::default_connection()?;
    connection
        .transaction(async |tx| {
            // Tests run inside the harness's own transaction, where the isolation is already set.
            if laravel::config().app.env != laravel::config::app::Environment::Testing {
                db::query!(tx, "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
                    .statement()
                    .await?;
            }
            let tables: Vec<String> = db::query!(
                tx,
                "SELECT tablename FROM pg_tables WHERE schemaname = 'public' ORDER BY tablename"
            )
            .select()
            .await?
            .iter()
            .filter_map(|r| r.try_get::<String>("tablename").ok())
            .filter(|t| t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .filter(|t| !FRAMEWORK_TABLES.contains(&t.as_str()))
            .collect();

            let mut dumped = Vec::new();
            for table in tables {
                let timestamps: Vec<String> = db::query!(
                    tx,
                    "SELECT column_name FROM information_schema.columns
                     WHERE table_schema = 'public' AND table_name = {table} AND data_type LIKE 'timestamp%'"
                )
                .select()
                .await?
                .iter()
                .filter_map(|r| r.try_get("column_name").ok())
                .collect();

                let sql = format!("SELECT to_jsonb(t) AS row FROM public.\"{table}\" t");
                let rows = tx.query(laravel::db::sqlx::AssertSqlSafe(sql)).select().await?;
                let rows: Vec<Map<String, Value>> = rows
                    .iter()
                    .filter_map(|r| r.try_get::<Value>("row").ok()?.as_object().cloned())
                    .map(|mut row| {
                        for column in &timestamps {
                            if let Some(Value::String(at)) = row.get(column) {
                                let iso = format!("{}Z", at.trim_end_matches('Z'));
                                row.insert(column.clone(), serde_json::json!({ "$date": iso }));
                            }
                        }
                        row
                    })
                    .collect();
                dumped.push((table, rows));
            }
            Ok(dumped)
        })
        .await
}

/// Runs a backup now, or the nightly one once its hour has come and today hasn't succeeded.
/// A cache lock keeps two runs, on any worker, from overlapping.
pub async fn run(trigger: &str) -> laravel::Result<Uuid> {
    let config = db::query!("SELECT * FROM backup_config WHERE id = 'platform'")
        .select_one()
        .await?
        .ok_or_else(|| refuse("Configure R2 before running a backup."))?;
    let day = utc_day();
    let dedupe_key = if trigger == "nightly" {
        format!("nightly:{day}")
    } else {
        format!("manual:{}", laravel::str::uuid())
    };

    cache::lock("backups:run", 30.minutes())?
        .get(async || run_locked(&config, trigger, &dedupe_key, &day).await)
        .await?
        .ok_or_else(|| refuse("A backup is already running."))
}

async fn run_locked(config: &laravel::db::AnyRow, trigger: &str, dedupe_key: &str, day: &str) -> laravel::Result<Uuid> {
    let existing = db::query!("SELECT id, status FROM backup_runs WHERE dedupe_key = {dedupe_key}")
        .select_one()
        .await?;
    if existing
        .as_ref()
        .is_some_and(|r| r.try_get::<String>("status").ok().as_deref() == Some("succeeded"))
    {
        return Err(refuse("Tonight's backup already succeeded."));
    }
    let at = now();
    let run_id: Uuid = match existing {
        Some(row) => {
            let id: Uuid = row.try_get("id")?;
            db::query!("UPDATE backup_runs SET status = 'running', error = NULL, started_at = {at}, finished_at = NULL WHERE id = {id}").update().await?;
            id
        }
        None => db::query!("INSERT INTO backup_runs (trigger, dedupe_key, status) VALUES ({trigger}, {dedupe_key}, 'running') RETURNING id")
            .scalar()
            .await?
            .expect("run"),
    };

    let attempt = async {
        let tables = dump_tables().await?;
        let mut objects = Vec::new();
        for (key, _) in storage::list(None).await? {
            let body = storage::get(&key).await?;
            objects.push((key, body));
        }
        let plaintext = archive::build(&crate::audit::iso_now(), &tables, &objects).map_err(|e| laravel::Error::msg(e.0))?;
        let key: [u8; 32] = unwrap_legacy_dek(&config.try_get::<String>("backup_key_wrapped")?)?
            .try_into()
            .map_err(|_| laravel::Error::msg("Stored backup key is invalid."))?;
        let sealed = archive::seal(&key, &plaintext).map_err(|e| laravel::Error::msg(e.0))?;

        let object_key = format!("recruvault/backups/{day}/{run_id}.rvbak");
        let secret = String::from_utf8(unwrap_legacy_dek(&config.try_get::<String>("r2_secret_wrapped")?)?).map_err(|_| laravel::Error::msg("Stored R2 secret is unreadable."))?;
        let (bucket, retain): (String, i32) = (config.try_get("r2_bucket")?, config.try_get("retain_count")?);
        let client = r2_client(&config.try_get::<String>("r2_account_id")?, &config.try_get::<String>("r2_access_key_id")?, &secret).await;
        client
            .put_object()
            .bucket(&bucket)
            .key(&object_key)
            .body(ByteStream::from(sealed.clone()))
            .content_type("application/octet-stream")
            .send()
            .await
            .map_err(|e| laravel::Error::msg(format!("Upload to R2 failed: {e}")))?;
        prune(&client, &bucket, retain, &object_key).await?;

        let (size, sum, done) = (sealed.len() as i64, archive::checksum(&sealed), now());
        db::query!(
            "UPDATE backup_runs SET status = 'succeeded', object_key = {object_key}, size_bytes = {size}, checksum = {sum}, finished_at = {done}, error = NULL WHERE id = {run_id}"
        )
        .update()
        .await?;
        audit::record(Entry::new(ActorType::System, None, "backup.completed", "backup_run", Some(&run_id.to_string()))).await
    }
    .await;

    if let Err(error) = attempt {
        let message: String = crate::observability::redact(&error.to_string())
            .chars()
            .take(240)
            .collect();
        let done = now();
        db::query!(
            "UPDATE backup_runs SET status = 'failed', error = {message}, finished_at = {done} WHERE id = {run_id}"
        )
        .update()
        .await?;
        tracing::error!(%run_id, "encrypted backup failed");
        audit::record(Entry::new(
            ActorType::System,
            None,
            "backup.failed",
            "backup_run",
            Some(&run_id.to_string()),
        ))
        .await?;
        return Err(refuse(message));
    }
    Ok(run_id)
}

async fn prune(client: &Client, bucket: &str, retain: i32, keep: &str) -> laravel::Result<()> {
    let mut keys: Vec<(String, i64)> = Vec::new();
    let mut token = None;
    loop {
        let page = client
            .list_objects_v2()
            .bucket(bucket)
            .prefix("recruvault/backups/")
            .set_continuation_token(token)
            .send()
            .await
            .map_err(|e| laravel::Error::msg(format!("Listing R2 backups failed: {e}")))?;
        keys.extend(
            page.contents()
                .iter()
                .filter_map(|o| Some((o.key()?.to_owned(), o.last_modified().map(|t| t.secs()).unwrap_or(0)))),
        );
        token = page
            .next_continuation_token()
            .map(str::to_owned)
            .filter(|_| page.is_truncated() == Some(true));
        if token.is_none() {
            break;
        }
    }

    keys.retain(|(key, _)| key != keep);
    keys.sort_by_key(|(_, modified)| std::cmp::Reverse(*modified));
    for (key, _) in keys.into_iter().skip((retain - 1).max(0) as usize) {
        client
            .delete_object()
            .bucket(bucket)
            .key(key)
            .send()
            .await
            .map_err(|e| laravel::Error::msg(format!("Pruning R2 backups failed: {e}")))?;
    }
    Ok(())
}

pub async fn nightly_if_due() -> laravel::Result<()> {
    let Some(config) = public_config().await? else {
        return Ok(());
    };
    let day = utc_day();
    let key = format!("nightly:{day}");
    let done = db::query!("SELECT 1 FROM backup_runs WHERE dedupe_key = {key} AND status = 'succeeded'")
        .select_one()
        .await?
        .is_some();
    let hour: i32 = now().strftime("%H").to_string().parse().unwrap_or(0);
    if !config.enabled || done || hour < config.hour_utc {
        return Ok(());
    }
    run("nightly").await.map(|_| ())
}
