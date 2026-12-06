use laravel::db::AnyTransaction;

/// Automated tools an organisation uses outside Recruvault, recorded for its APP 1.7 register.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(
        "CREATE TABLE IF NOT EXISTS automation_register_entries (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            org_id uuid NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            name text NOT NULL,
            description text NOT NULL,
            personal_information jsonb DEFAULT '[]'::jsonb NOT NULL,
            decision_type text NOT NULL CHECK (decision_type IN ('solely_automated', 'substantially_assists', 'not_significant')),
            decision_reason text,
            human_oversight text NOT NULL,
            opt_out text NOT NULL,
            enabled boolean DEFAULT true NOT NULL,
            created_by text NOT NULL,
            updated_by text NOT NULL,
            created_at timestamp DEFAULT now() NOT NULL,
            updated_at timestamp DEFAULT now() NOT NULL
        )",
    )
    .statement()
    .await?;
    tx.query("CREATE INDEX IF NOT EXISTS automation_register_entries_org_idx ON automation_register_entries (org_id, created_at)")
        .statement()
        .await?;

    Ok(())
}
