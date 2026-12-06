use laravel::db::AnyTransaction;

/// Sign-in moves from better-auth's `session` table to Laravel's `sessions` table. Unlocks and
/// link sessions tied to better-auth sessions can't outlive the switch, so they're cleared and
/// their foreign keys dropped; `session_id` now holds a Laravel session ID...
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query("DELETE FROM vault_unlocks").statement().await?;
    tx.query(
        "DO $$
         DECLARE fk record;
         BEGIN
           FOR fk IN
             SELECT c.conname, c.conrelid::regclass AS tbl FROM pg_constraint c
             WHERE c.contype = 'f' AND c.confrelid = 'public.\"session\"'::regclass
           LOOP
             EXECUTE format('ALTER TABLE %s DROP CONSTRAINT %I', fk.tbl, fk.conname);
           END LOOP;
         END $$;",
    )
    .unprepared()
    .await?;

    tx.query("ALTER TABLE sessions ALTER COLUMN user_id TYPE text USING user_id::text")
        .statement()
        .await?;

    tx.query("CREATE INDEX IF NOT EXISTS vault_unlocks_expires_idx ON vault_unlocks (expires_at)")
        .statement()
        .await?;

    // better-auth passwords live on `account`; Laravel reads them from the user row...
    tx.query("ALTER TABLE \"user\" ADD COLUMN IF NOT EXISTS password text").statement().await?;
    tx.query("ALTER TABLE \"user\" ADD COLUMN IF NOT EXISTS remember_token varchar(100)").statement().await?;
    tx.query(
        "UPDATE \"user\" u SET password = a.password
         FROM account a WHERE a.user_id = u.id AND a.provider_id = 'credential' AND a.password IS NOT NULL AND u.password IS NULL",
    )
    .statement()
    .await?;

    Ok(())
}
