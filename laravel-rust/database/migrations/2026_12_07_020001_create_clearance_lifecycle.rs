use laravel::db::AnyTransaction;

/// The clearance lifecycle. Level and CSID stay in the encrypted wallet items; this adds what
/// the reminder job must read without the seeker's key (status, next revalidation date) beside a
/// per-record encrypted blob for the rest. Submission snapshots and Security Officer attestations
/// are sealed to the organisation like other submission values.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    for statement in [
        "CREATE TABLE IF NOT EXISTS clearance_records (
            candidate_account_id uuid PRIMARY KEY REFERENCES candidate_accounts(id) ON DELETE CASCADE,
            status text NOT NULL CHECK (status IN ('active', 'inactive', 'expired')),
            sponsor_type text NOT NULL DEFAULT 'unknown' CHECK (sponsor_type IN ('commonwealth', 'disp', 'unknown')),
            details_encrypted text,
            dek_id uuid,
            next_revalidation_on date,
            changing_employer boolean NOT NULL DEFAULT false,
            reminders_enabled boolean NOT NULL DEFAULT true,
            created_at timestamp NOT NULL DEFAULT now(),
            updated_at timestamp NOT NULL DEFAULT now()
        )",
        "CREATE TABLE IF NOT EXISTS clearance_reminders (
            candidate_account_id uuid NOT NULL REFERENCES candidate_accounts(id) ON DELETE CASCADE,
            revalidation_on date NOT NULL,
            threshold_months integer NOT NULL,
            sent_at timestamp NOT NULL DEFAULT now(),
            PRIMARY KEY (candidate_account_id, revalidation_on, threshold_months)
        )",
        "CREATE TABLE IF NOT EXISTS submission_clearances (
            submission_id uuid PRIMARY KEY REFERENCES submissions(id) ON DELETE CASCADE,
            value_encrypted text NOT NULL,
            dek_id uuid NOT NULL,
            created_at timestamp NOT NULL DEFAULT now()
        )",
        "CREATE TABLE IF NOT EXISTS clearance_attestations (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
            submission_id uuid NOT NULL UNIQUE REFERENCES submissions(id) ON DELETE CASCADE,
            org_id uuid NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            attested_by text NOT NULL REFERENCES \"user\"(id),
            confirmed_on date NOT NULL,
            details_encrypted text NOT NULL,
            dek_id uuid NOT NULL,
            created_at timestamp NOT NULL DEFAULT now(),
            updated_at timestamp NOT NULL DEFAULT now()
        )",
        "CREATE INDEX IF NOT EXISTS clearance_attestations_org_idx ON clearance_attestations (org_id)",
        "ALTER TABLE requests ADD COLUMN IF NOT EXISTS clearance_required text
            CHECK (clearance_required IN ('baseline', 'nv1', 'nv2', 'pv', 'tspa'))",
        "ALTER TABLE requests ADD COLUMN IF NOT EXISTS clearance_sponsor text NOT NULL DEFAULT 'none'
            CHECK (clearance_sponsor IN ('none', 'disp_1', 'disp_2', 'disp_3', 'commonwealth'))",
    ] {
        tx.query(statement).statement().await?;
    }
    Ok(())
}
