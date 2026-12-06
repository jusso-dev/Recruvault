use laravel::db::AnyTransaction;

/// Every generated privacy-policy disclosure, kept so an organisation can show what it published
/// and when. Rows are never updated.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(
        "CREATE TABLE IF NOT EXISTS automation_disclosures (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            org_id uuid NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            version integer NOT NULL,
            registry_version text NOT NULL,
            body text NOT NULL,
            sha256 text NOT NULL,
            generated_by text NOT NULL,
            created_at timestamp DEFAULT now() NOT NULL,
            CONSTRAINT automation_disclosures_org_version_unique UNIQUE (org_id, version)
        )",
    )
    .statement()
    .await?;

    Ok(())
}
