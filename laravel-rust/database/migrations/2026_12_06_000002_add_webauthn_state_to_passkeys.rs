use laravel::db::AnyTransaction;

/// Passkeys registered by the Rust app store webauthn-rs's full credential. Rows better-auth
/// registered keep only the COSE key and counter, and are upgraded on their next use...
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query("ALTER TABLE passkey ADD COLUMN IF NOT EXISTS webauthn jsonb").statement().await?;
    tx.query("CREATE UNIQUE INDEX IF NOT EXISTS passkey_credential_id_idx ON passkey (credential_i_d)")
        .statement()
        .await?;

    Ok(())
}
