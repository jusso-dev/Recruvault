use app::access::guards::require_candidate;
use app::crypto::keys::{self, NewVault};
use app::crypto::vault::random_bytes;
use app::documents::migration;
use app::models::User;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::SignedDuration;

async fn legacy_wallet_document(email: &str) -> laravel::Result<(laravel::str::Uuid, laravel::str::Uuid)> {
    let user = create!(User::factory() { email: email }).await?;
    let ctx = require_candidate(Some(&user)).await?;
    let account = ctx.candidate_account_id;
    let id: laravel::str::Uuid = db::query!(
        "INSERT INTO wallet_documents (candidate_account_id, kind, file_name, content_type, storage_key, scan_status)
         VALUES ({account}, 'resume', 'cv.pdf', 'application/pdf', 'legacy/missing-object', 'clean') RETURNING id"
    )
    .scalar()
    .await?
    .expect("inserted");
    Ok((account, id))
}

#[laravel::test]
async fn documents_wait_for_their_owner_to_enrol(_app: Application) -> laravel::Result<()> {
    legacy_wallet_document("waiting@example.com").await?;
    assert_eq!(migration::count_legacy().await?, 1);

    let report = migration::run(25, SignedDuration::ZERO).await?;
    assert_eq!(
        (report.awaiting_enrollment, report.migrated, report.remaining),
        (1, 0, 1)
    );
    Ok(())
}

#[laravel::test]
async fn an_unreadable_original_is_left_in_place_after_the_last_attempt(_app: Application) -> laravel::Result<()> {
    let (account, id) = legacy_wallet_document("unreadable@example.com").await?;
    keys::insert_vault_key(NewVault::active("candidate", account, &random_bytes::<32>())).await?;

    // The object store is unreachable in tests, so every attempt fails before anything is written.
    let mut gave_up = 0;
    for _ in 0..5 {
        gave_up += migration::run(25, SignedDuration::ZERO).await?.failed;
    }
    assert_eq!(gave_up, 1);

    let state: Option<String> = db::query!("SELECT state FROM document_migrations WHERE document_id = {id}")
        .scalar()
        .await?;
    assert_eq!(state.as_deref(), Some("failed"));
    let row = db::query!("SELECT storage_key, envelope_version, dek_id FROM wallet_documents WHERE id = {id}")
        .select_one()
        .await?
        .expect("document");
    assert_eq!(row.try_get::<String>("storage_key")?, "legacy/missing-object");
    assert_eq!(row.try_get::<i32>("envelope_version")?, 0);
    assert!(row.try_get::<Option<laravel::str::Uuid>>("dek_id")?.is_none());
    assert_eq!(migration::count_legacy().await?, 0, "failed documents leave the queue");
    Ok(())
}
