use app::access::guards::{UnlockedVault, require_candidate};
use app::crypto::keys::{self, KeyMaterial, NewVault};
use app::crypto::vault::random_bytes;
use app::domain::{retention, wallet};
use app::models::{DataKey, User, WalletItem};
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;

async fn seeker() -> laravel::Result<(User, app::access::guards::CandidateContext, UnlockedVault)> {
    let user = create!(User::factory() { email: "seeker@example.com" }).await?;
    let ctx = require_candidate(Some(&user)).await?;
    let crk = random_bytes::<32>().to_vec();
    let vault = keys::insert_vault_key(NewVault::active("candidate", ctx.candidate_account_id, &crk)).await?;
    Ok((
        user,
        ctx,
        UnlockedVault {
            crk,
            vault_key_id: vault.id,
            vault_version: vault.version,
        },
    ))
}

#[laravel::test]
async fn replacing_a_credential_shreds_the_old_value(_app: Application) -> laravel::Result<()> {
    let (_, ctx, vault) = seeker().await?;

    wallet::upsert_item(&ctx, &vault, "clearance_level", "nv1").await?;
    let first = WalletItem::query().first().await?.expect("item");
    wallet::upsert_item(&ctx, &vault, "clearance_level", "nv2").await?;
    let second = WalletItem::query().first().await?.expect("item");

    assert_eq!(WalletItem::query().count().await?, 1);
    assert!(
        DataKey::find(first.dek_id)
            .await?
            .expect("old key")
            .shredded_at
            .is_some()
    );
    assert_eq!(
        keys::decrypt_field(
            &second.value_encrypted,
            second.dek_id,
            &KeyMaterial::crk(vault.crk.clone())
        )
        .await?,
        "nv2"
    );
    assert!(wallet::upsert_item(&ctx, &vault, "passport_number", "x").await.is_err());

    Ok(())
}

#[laravel::test]
async fn erasure_shreds_everything_and_leaves_a_tombstone(app: Application) -> laravel::Result<()> {
    let (user, ctx, vault) = seeker().await?;
    wallet::upsert_item(&ctx, &vault, "clearance_id", "CL-42").await?;
    let item = WalletItem::query().first().await?.expect("item");

    let erasure = retention::erase_candidate(ctx.candidate_account_id)
        .await?
        .expect("erasure record");

    assert!(DataKey::find(item.dek_id).await?.expect("key").wrapped_key.is_none());
    assert_eq!(WalletItem::query().count().await?, 0);
    let tombstone = User::find(user.id.clone()).await?.expect("tombstone");
    assert!(tombstone.erased_at.is_some());
    assert!(tombstone.email.ends_with("@erased.invalid"));
    assert!(tombstone.password.is_none());

    let vault_status: String = db::query!("SELECT status FROM vault_keys WHERE id = {vault.vault_key_id}")
        .scalar()
        .await?
        .expect("vault");
    assert_eq!(vault_status, "shredded");
    let finished: bool = db::query!("SELECT keys_shredded_at IS NOT NULL FROM erasure_records WHERE id = {erasure}")
        .scalar()
        .await?
        .expect("record");
    assert!(finished);

    // Running again is safe, and the account can never sign in...
    assert_eq!(
        retention::erase_candidate(ctx.candidate_account_id).await?,
        Some(erasure)
    );
    app.post("/sign-in")
        .form([("email", "seeker@example.com"), ("password", "password")])
        .await
        .assert_guest();

    Ok(())
}
