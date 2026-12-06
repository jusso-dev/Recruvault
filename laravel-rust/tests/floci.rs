//! Against the homelab's Floci AWS emulator. Skipped unless `FLOCI_ENDPOINT` is set, e.g.
//! `FLOCI_ENDPOINT=http://192.168.1.19:4566 cargo test --test floci`. Floci accepts the public
//! `test`/`test` credentials; nothing here touches real AWS.

use app::access::guards::require_candidate;
use app::backups::{self, ConfigInput, archive, restore};
use app::crypto::keys::{self, NewVault};
use app::crypto::vault::random_bytes;
use app::documents::{migration, storage};
use app::models::{Organisation, User};
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::SignedDuration;

const BUCKET: &str = "recruvault-rust-floci";
const BACKUP_BUCKET: &str = "recruvault-rust-floci-backups";

fn endpoint() -> Option<String> {
    std::env::var("FLOCI_ENDPOINT").ok().filter(|v| !v.is_empty())
}

fn floci_app() -> Application {
    let url = endpoint().unwrap_or_else(|| "http://127.0.0.1:9".into());
    // SAFETY: set before the app and any SDK client exist; this binary runs Floci tests only.
    unsafe {
        std::env::set_var("BACKUP_R2_ENDPOINT", &url);
        std::env::set_var("AWS_ENDPOINT_URL", &url);
        std::env::set_var("AWS_REGION", "us-east-1");
    }
    app::testing::configure()
        .with_env("S3_ENDPOINT", url)
        .with_env("S3_BUCKET", BUCKET)
        .with_env("AWS_REGION", "us-east-1")
        .with_env("S3_SERVER_SIDE_ENCRYPTION", "false")
        .create()
}

async fn s3() -> aws_sdk_s3::Client {
    let config = aws_sdk_s3::config::Builder::new()
        .behavior_version(aws_sdk_s3::config::BehaviorVersion::latest())
        .region(aws_sdk_s3::config::Region::new("us-east-1"))
        .endpoint_url(endpoint().expect("FLOCI_ENDPOINT"))
        .force_path_style(true)
        .credentials_provider(aws_sdk_s3::config::Credentials::new(
            "test", "test", None, None, "floci",
        ))
        .build();
    aws_sdk_s3::Client::from_conf(config)
}

async fn ensure_bucket(name: &str) {
    let client = s3().await;
    if client.head_bucket().bucket(name).send().await.is_err() {
        client.create_bucket().bucket(name).send().await.expect("create bucket");
    }
}

#[laravel::test(app = floci_app)]
async fn objects_round_trip_through_s3(_app: Application) -> laravel::Result<()> {
    if endpoint().is_none() {
        return Ok(());
    }
    ensure_bucket(BUCKET).await;
    assert!(storage::ready().await, "bucket reachable");

    let key = storage::opaque_key(storage::Scope::Org, laravel::str::uuid());
    storage::put(&key, b"ciphertext-bytes".to_vec(), "application/octet-stream").await?;
    assert_eq!(storage::get(&key).await?, b"ciphertext-bytes");
    assert!(storage::list(Some("org/")).await?.iter().any(|(k, _)| *k == key));

    storage::delete(&key).await?;
    let missing = storage::get(&key).await.expect_err("deleted");
    assert!(storage::is_missing(&missing));
    Ok(())
}

#[laravel::test(app = floci_app)]
async fn a_legacy_object_is_sealed_in_place(_app: Application) -> laravel::Result<()> {
    if endpoint().is_none() {
        return Ok(());
    }
    ensure_bucket(BUCKET).await;
    let user = create!(User::factory() { email: "floci-legacy@example.com" }).await?;
    let account = require_candidate(Some(&user)).await?.candidate_account_id;
    let crk = random_bytes::<32>().to_vec();
    keys::insert_vault_key(NewVault::active("candidate", account, &crk)).await?;

    let original = b"%PDF-1.7 legacy plaintext resume".to_vec();
    let legacy_key = format!("legacy/{}", laravel::str::uuid());
    storage::put(&legacy_key, original.clone(), "application/pdf").await?;
    let id: laravel::str::Uuid = db::query!(
        "INSERT INTO wallet_documents (candidate_account_id, kind, file_name, content_type, storage_key, scan_status)
         VALUES ({account}, 'resume', 'cv.pdf', 'application/pdf', {legacy_key}, 'clean') RETURNING id"
    )
    .scalar()
    .await?
    .expect("row");

    let report = migration::run(25, SignedDuration::ZERO).await?;
    assert_eq!((report.migrated, report.remaining), (1, 0));

    let row = db::query!("SELECT storage_key, envelope_version, dek_id FROM wallet_documents WHERE id = {id}")
        .select_one()
        .await?
        .expect("row");
    let new_key: String = row.try_get("storage_key")?;
    assert_ne!(new_key, legacy_key);
    assert_eq!(row.try_get::<i32>("envelope_version")?, 2);
    let sealed = storage::get(&new_key).await?;
    assert!(
        !sealed.windows(original.len()).any(|w| w == original.as_slice()),
        "stored bytes are ciphertext"
    );
    let queued: Option<i64> = db::query!("SELECT count(*) FROM deletion_tasks WHERE storage_key = {legacy_key}")
        .scalar()
        .await?;
    assert_eq!(queued, Some(1), "the plaintext original is queued for deletion");
    Ok(())
}

#[laravel::test(app = floci_app)]
async fn a_backup_uploads_to_the_bucket_and_restores(_app: Application) -> laravel::Result<()> {
    if endpoint().is_none() {
        return Ok(());
    }
    ensure_bucket(BUCKET).await;
    ensure_bucket(BACKUP_BUCKET).await;
    create!(Organisation {
        name: "Floci Org",
        slug: "floci-org"
    })
    .await?;
    let object = format!("org/{}/{}", laravel::str::uuid(), laravel::str::uuid());
    storage::put(&object, b"sealed-document".to_vec(), "application/octet-stream").await?;

    let revealed = backups::save_config(
        ConfigInput {
            enabled: true,
            hour_utc: 16,
            retain_count: 2,
            r2_account_id: "0123456789abcdef0123456789abcdef".into(),
            r2_bucket: BACKUP_BUCKET.into(),
            r2_access_key_id: "testtesttest".into(),
            r2_secret: Some("test-secret-for-floci-only".into()),
        },
        "floci-test",
    )
    .await?
    .expect("first save reveals the backup key");

    let mut runs = Vec::new();
    for _ in 0..3 {
        runs.push(backups::run("manual").await?);
    }
    let latest = runs.last().copied().expect("run");
    let object_key: String = db::query!("SELECT object_key FROM backup_runs WHERE id = {latest}")
        .scalar()
        .await?
        .expect("key");

    let client = s3().await;
    let listed = client
        .list_objects_v2()
        .bucket(BACKUP_BUCKET)
        .prefix("recruvault/backups/")
        .send()
        .await
        .expect("list");
    let names: Vec<String> = listed
        .contents()
        .iter()
        .filter_map(|o| o.key().map(str::to_owned))
        .collect();
    assert!(names.contains(&object_key));
    assert!(names.len() <= 2, "pruned to the retain count, found {}", names.len());

    let downloaded = client
        .get_object()
        .bucket(BACKUP_BUCKET)
        .key(&object_key)
        .send()
        .await
        .expect("download")
        .body
        .collect()
        .await
        .expect("body")
        .into_bytes()
        .to_vec();
    assert!(downloaded.starts_with(archive::MAGIC));
    let contents = restore::open(&downloaded, &revealed)?;
    assert!(
        contents
            .objects
            .iter()
            .any(|(k, body)| *k == object && body == b"sealed-document")
    );
    assert!(
        contents
            .tables
            .iter()
            .any(|(t, rows)| t == "organisations" && !rows.is_empty())
    );

    let report = restore::into_database(&contents, true).await?;
    assert!(report.tables.iter().any(|(t, n)| t == "organisations" && *n >= 1));
    Ok(())
}

fn floci_sms_app() -> Application {
    // SAFETY: as in floci_app.
    unsafe {
        std::env::set_var(
            "AWS_ENDPOINT_URL",
            endpoint().unwrap_or_else(|| "http://127.0.0.1:9".into()),
        );
    }
    let url = endpoint().unwrap_or_else(|| "http://127.0.0.1:9".into());
    app::testing::configure()
        .with_env("S3_ENDPOINT", url)
        .with_env("AWS_REGION", "us-east-1")
        .with_env("SMS_ENABLED", "true")
        .create()
}

#[laravel::test(app = floci_sms_app)]
async fn sms_publishes_through_sns(_app: Application) -> laravel::Result<()> {
    if endpoint().is_none() {
        return Ok(());
    }
    let org = create!(Organisation {
        name: "Floci SMS",
        slug: "floci-sms"
    })
    .await?;
    assert!(app::sms::send(org.id, "+61400000000", "Your secure link").await?);
    let status: Option<String> = db::query!("SELECT status FROM sms_events WHERE org_id = {org.id}")
        .scalar()
        .await?;
    assert_eq!(status.as_deref(), Some("sent"));
    Ok(())
}
