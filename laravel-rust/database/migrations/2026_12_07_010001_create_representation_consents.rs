use laravel::db::AnyTransaction;

/// Right-to-represent: a buyer's opportunity reference on roles, and the candidate's per-role or
/// per-opportunity grant. Candidates match by account, or by a keyed hash of their verified email
/// so plaintext is never stored for matching...
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query("ALTER TABLE requests ADD COLUMN IF NOT EXISTS opportunity_ref text")
        .statement()
        .await?;
    tx.query("ALTER TABLE requests ADD COLUMN IF NOT EXISTS representation_required boolean DEFAULT false NOT NULL")
        .statement()
        .await?;
    tx.query("CREATE INDEX IF NOT EXISTS requests_opportunity_ref_idx ON requests (opportunity_ref)")
        .statement()
        .await?;

    tx.query(
        "CREATE TABLE IF NOT EXISTS representation_consents (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            org_id uuid NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            request_id uuid NOT NULL REFERENCES requests(id) ON DELETE CASCADE,
            submission_id uuid REFERENCES submissions(id) ON DELETE SET NULL,
            scope text NOT NULL CHECK (scope IN ('role', 'opportunity')),
            opportunity_ref text,
            candidate_account_id uuid REFERENCES candidate_accounts(id) ON DELETE CASCADE,
            email_hash text NOT NULL,
            notice_version text NOT NULL,
            notice_text text NOT NULL,
            granted_at timestamp DEFAULT now() NOT NULL,
            expires_at timestamp,
            revoked_at timestamp,
            duplicate_detected_at timestamp,
            CHECK (scope = 'role' OR opportunity_ref IS NOT NULL)
        )",
    )
    .statement()
    .await?;
    for index in [
        "CREATE INDEX IF NOT EXISTS representation_consents_submission_idx ON representation_consents (submission_id)",
        "CREATE INDEX IF NOT EXISTS representation_consents_candidate_idx ON representation_consents (candidate_account_id)",
        "CREATE INDEX IF NOT EXISTS representation_consents_email_idx ON representation_consents (email_hash)",
        "CREATE INDEX IF NOT EXISTS representation_consents_ref_idx ON representation_consents (opportunity_ref)",
    ] {
        tx.query(index).statement().await?;
    }

    Ok(())
}
