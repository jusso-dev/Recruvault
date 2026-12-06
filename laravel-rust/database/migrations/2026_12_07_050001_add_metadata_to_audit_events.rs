use laravel::db::AnyTransaction;

/// Structured context for an audit event, such as who made a stage decision and whether any
/// registered automation contributed. Like `ip` and `user_agent` it sits outside the hashed
/// canonical form, so existing chains still verify.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query("ALTER TABLE audit_events ADD COLUMN IF NOT EXISTS metadata jsonb")
        .statement()
        .await?;

    Ok(())
}
