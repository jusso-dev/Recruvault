use laravel::db::AnyTransaction;

/// Consented talent rediscovery. An opt-in is one candidate's revocable, expiring permission for
/// one organisation to consider them for future roles, with the preference snapshot they chose to
/// share. Suggestions record a human's decision on each match, so decided rows outlive refreshes.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(
        r#"CREATE TABLE IF NOT EXISTS "talent_pool_opt_ins" (
            "id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            "candidate_account_id" uuid NOT NULL REFERENCES "candidate_accounts"("id") ON DELETE CASCADE,
            "org_id" uuid NOT NULL REFERENCES "organisations"("id") ON DELETE CASCADE,
            "skills" jsonb DEFAULT '[]'::jsonb NOT NULL,
            "locations" jsonb DEFAULT '[]'::jsonb NOT NULL,
            "clearance_level" text,
            "availability" text,
            "granted_at" timestamp DEFAULT now() NOT NULL,
            "expires_at" timestamp NOT NULL,
            "revoked_at" timestamp,
            "expired_at" timestamp,
            "reminder_sent_at" timestamp,
            "created_at" timestamp DEFAULT now() NOT NULL,
            "updated_at" timestamp DEFAULT now() NOT NULL
        )"#,
    )
    .statement()
    .await?;
    tx.query(
        "CREATE UNIQUE INDEX IF NOT EXISTS talent_pool_opt_ins_candidate_org_idx ON talent_pool_opt_ins (candidate_account_id, org_id)",
    )
    .statement()
    .await?;
    tx.query("CREATE INDEX IF NOT EXISTS talent_pool_opt_ins_org_idx ON talent_pool_opt_ins (org_id)")
        .statement()
        .await?;

    tx.query(
        r#"CREATE TABLE IF NOT EXISTS "talent_pool_suggestions" (
            "id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            "org_id" uuid NOT NULL REFERENCES "organisations"("id") ON DELETE CASCADE,
            "request_id" uuid NOT NULL REFERENCES "requests"("id") ON DELETE CASCADE,
            "opt_in_id" uuid NOT NULL REFERENCES "talent_pool_opt_ins"("id") ON DELETE CASCADE,
            "score" integer DEFAULT 0 NOT NULL,
            "matched_skills" jsonb DEFAULT '[]'::jsonb NOT NULL,
            "clearance_met" boolean,
            "status" text DEFAULT 'open' NOT NULL CHECK ("status" IN ('open', 'invited', 'dismissed')),
            "shown_at" timestamp,
            "access_token_id" uuid REFERENCES "access_tokens"("id") ON DELETE SET NULL,
            "decided_by" text,
            "decided_at" timestamp,
            "created_at" timestamp DEFAULT now() NOT NULL,
            "updated_at" timestamp DEFAULT now() NOT NULL
        )"#,
    )
    .statement()
    .await?;
    tx.query(
        "CREATE UNIQUE INDEX IF NOT EXISTS talent_pool_suggestions_request_opt_in_idx ON talent_pool_suggestions (request_id, opt_in_id)",
    )
    .statement()
    .await?;
    tx.query("CREATE INDEX IF NOT EXISTS talent_pool_suggestions_org_idx ON talent_pool_suggestions (org_id)")
        .statement()
        .await?;

    // The clearance a role needs, for showing each suggestion's shared clearance against it...
    tx.query("ALTER TABLE requests ADD COLUMN IF NOT EXISTS clearance_required text")
        .statement()
        .await?;

    Ok(())
}
