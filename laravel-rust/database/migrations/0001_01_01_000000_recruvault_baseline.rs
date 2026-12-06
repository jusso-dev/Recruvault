use laravel::db::AnyTransaction;

const BASELINE: &str = include_str!("../sql/drizzle_baseline.sql");
const DRIZZLE_MIGRATIONS: i64 = 14;

/// Adopts the schema the TypeScript app built with Drizzle. A database Drizzle fully migrated
/// keeps its tables and data; a fresh database gets the same schema...
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let drizzle_ran = tx
        .query("SELECT to_regclass('drizzle.__drizzle_migrations') IS NOT NULL")
        .scalar::<bool>()
        .await?
        .unwrap_or(false);

    if drizzle_ran {
        let applied = tx
            .query("SELECT count(*) FROM drizzle.__drizzle_migrations")
            .scalar::<i64>()
            .await?
            .unwrap_or(0);

        if applied == DRIZZLE_MIGRATIONS {
            return Ok(());
        }

        return Err(laravel::Error::msg(format!(
            "Drizzle applied {applied} of {DRIZZLE_MIGRATIONS} migrations. Run the TypeScript app's `npm run db:migrate` to finish them before switching to the Rust app."
        )));
    }

    tx.query(BASELINE).unprepared().await?;

    Ok(())
}
