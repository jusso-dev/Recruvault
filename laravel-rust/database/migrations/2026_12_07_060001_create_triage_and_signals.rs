use laravel::db::AnyTransaction;

/// Must-have criteria per role, keyed fingerprints of what an applicant submitted, and the
/// integrity signals derived from them. Fingerprints are per-organisation HMACs, never plaintext,
/// and go when the submission is purged; signals carry only an explanation a recruiter can read.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(
        "CREATE TABLE IF NOT EXISTS role_must_haves (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            org_id uuid NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            request_id uuid NOT NULL REFERENCES requests(id) ON DELETE CASCADE,
            kind text NOT NULL,
            value text NOT NULL,
            created_by text NOT NULL,
            created_at timestamp DEFAULT now() NOT NULL,
            CONSTRAINT role_must_haves_request_kind_unique UNIQUE (request_id, kind)
        )",
    )
    .statement()
    .await?;

    tx.query(
        "CREATE TABLE IF NOT EXISTS submission_fingerprints (
            submission_id uuid NOT NULL REFERENCES submissions(id) ON DELETE CASCADE,
            org_id uuid NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            kind text NOT NULL,
            digest text NOT NULL,
            PRIMARY KEY (submission_id, kind, digest)
        )",
    )
    .statement()
    .await?;
    tx.query(
        "CREATE INDEX IF NOT EXISTS submission_fingerprints_lookup_idx ON submission_fingerprints (org_id, kind, digest)",
    )
    .statement()
    .await?;

    tx.query(
        "CREATE TABLE IF NOT EXISTS submission_signals (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            org_id uuid NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            submission_id uuid NOT NULL REFERENCES submissions(id) ON DELETE CASCADE,
            kind text NOT NULL,
            severity text NOT NULL CHECK (severity IN ('info', 'warn')),
            explanation text NOT NULL,
            related_submission_ids jsonb DEFAULT '[]'::jsonb NOT NULL,
            status text DEFAULT 'open' NOT NULL CHECK (status IN ('open', 'reviewed', 'dismissed')),
            review_note text,
            reviewed_by text,
            reviewed_at timestamp,
            created_at timestamp DEFAULT now() NOT NULL,
            updated_at timestamp DEFAULT now() NOT NULL,
            CONSTRAINT submission_signals_submission_kind_unique UNIQUE (submission_id, kind)
        )",
    )
    .statement()
    .await?;
    tx.query("CREATE INDEX IF NOT EXISTS submission_signals_org_status_idx ON submission_signals (org_id, status)")
        .statement()
        .await?;

    Ok(())
}
