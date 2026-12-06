use app::auth::users::{check_better_auth_hash, is_better_auth_hash, upgrade_legacy_password};
use app::crypto::keys::{self, KeyMaterial, NewVault, WrapSpec};
use app::crypto::vault::random_bytes;
use app::models::{DataKey, Organisation, User};
use laravel::model::create;
use laravel::testing::prelude::*;

async fn organisation() -> laravel::Result<Organisation> {
    create!(Organisation {
        name: "Acme",
        slug: laravel::str::random(12).to_lowercase()
    })
    .await
}

#[laravel::test]
async fn crk_wrapped_fields_round_trip_only_with_the_customer_key(_app: Application) -> laravel::Result<()> {
    let org = organisation().await?;
    let crk = random_bytes::<32>().to_vec();
    keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;

    let wrap = WrapSpec::Crk {
        crk: crk.clone(),
        owner_type: "organisation".into(),
        owner_id: org.id,
        purpose: "field".into(),
        key_version: 1,
    };
    let (ciphertext, dek_id) = keys::encrypt_field("TS//SV clearance", &wrap).await?;

    assert_eq!(
        keys::decrypt_field(&ciphertext, dek_id, &KeyMaterial::crk(crk)).await?,
        "TS//SV clearance"
    );
    assert!(
        keys::decrypt_field(&ciphertext, dek_id, &KeyMaterial::crk(random_bytes::<32>().to_vec()))
            .await
            .is_err()
    );
    assert!(
        keys::decrypt_field(&ciphertext, dek_id, &KeyMaterial::default())
            .await
            .is_err()
    );

    Ok(())
}

#[laravel::test]
async fn sealed_keys_open_with_the_vault_private_key(_app: Application) -> laravel::Result<()> {
    let org = organisation().await?;
    let crk = random_bytes::<32>().to_vec();
    let vault = keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;

    let wrap = WrapSpec::Sealed {
        recipient_public_key: vault.public_key.clone(),
        owner_type: "organisation".into(),
        owner_id: org.id,
        purpose: "submission".into(),
        key_version: 1,
    };
    let (ciphertext, dek_id) = keys::encrypt_field("resume text", &wrap).await?;

    assert_eq!(
        keys::decrypt_field(&ciphertext, dek_id, &KeyMaterial::crk(crk)).await?,
        "resume text"
    );

    Ok(())
}

#[laravel::test]
async fn inserts_fail_when_the_key_version_is_not_active(_app: Application) -> laravel::Result<()> {
    let org = organisation().await?;
    let crk = random_bytes::<32>().to_vec();
    keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;

    let stale = WrapSpec::Crk {
        crk,
        owner_type: "organisation".into(),
        owner_id: org.id,
        purpose: "field".into(),
        key_version: 2,
    };
    let error = keys::encrypt_field("x", &stale).await.unwrap_err();

    assert!(error.to_string().contains("encryption key changed"));

    Ok(())
}

#[laravel::test]
async fn shredded_keys_cannot_decrypt(_app: Application) -> laravel::Result<()> {
    let link = WrapSpec::Link {
        link_secret: "secret".into(),
        purpose: "evidence".into(),
        link_id: None,
    };
    let (ciphertext, dek_id) = keys::encrypt_field("value", &link).await?;
    let material = KeyMaterial {
        link_secret: Some("secret".into()),
        ..KeyMaterial::default()
    };

    assert_eq!(keys::decrypt_field(&ciphertext, dek_id, &material).await?, "value");

    keys::shred_data_key(dek_id).await?;

    let row = DataKey::find(dek_id).await?.expect("data key");
    assert!(row.wrapped_key.is_none() && row.shredded_at.is_some());
    assert!(keys::decrypt_field(&ciphertext, dek_id, &material).await.is_err());

    Ok(())
}

#[laravel::test]
async fn better_auth_passwords_upgrade_to_bcrypt_on_a_correct_password(_app: Application) -> laravel::Result<()> {
    let vectors: serde_json::Value = serde_json::from_str(include_str!("fixtures/crypto-vectors.json")).unwrap();
    let legacy = vectors["betterAuthPassword"].as_str().unwrap();

    assert!(is_better_auth_hash(legacy));
    assert!(check_better_auth_hash("correct horse battery", legacy).await);
    assert!(!check_better_auth_hash("wrong horse battery", legacy).await);

    let user = create!(User::factory() { email: "legacy@example.com" }).await?;
    let id = user.id.clone();
    laravel::db::query!("UPDATE \"user\" SET password = {legacy} WHERE id = {id}")
        .update()
        .await?;

    upgrade_legacy_password("LEGACY@example.com", "wrong horse battery").await?;
    let unchanged = User::find(id.clone()).await?.unwrap();
    assert_eq!(unchanged.password.unwrap().as_str(), legacy);

    upgrade_legacy_password("legacy@example.com", "correct horse battery").await?;
    let upgraded = User::find(id).await?.unwrap().password.unwrap();
    assert!(upgraded.as_str().starts_with("$2"));
    assert!(laravel::hash::check("correct horse battery", &upgraded).await);

    Ok(())
}
