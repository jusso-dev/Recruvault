use laravel::db::AnyTransaction;

/// Contractor timesheets keyed to a placed submission. A setup holds the client approver, sealed
/// under its own data key; each period keeps every revision; approval links store only a hash.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(
        "CREATE TABLE timesheet_setups (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            org_id uuid NOT NULL REFERENCES organisations (id) ON DELETE CASCADE,
            submission_id uuid NOT NULL UNIQUE REFERENCES submissions (id) ON DELETE CASCADE,
            approver_name_encrypted text NOT NULL,
            approver_email_encrypted text NOT NULL,
            dek_id uuid NOT NULL,
            period_end_weekday integer DEFAULT 7 NOT NULL CHECK (period_end_weekday BETWEEN 1 AND 7),
            unit text DEFAULT 'hours' NOT NULL CHECK (unit IN ('hours', 'days')),
            expected_quantity double precision CHECK (expected_quantity IS NULL OR expected_quantity >= 0),
            starts_on date NOT NULL,
            enabled_by text NOT NULL,
            created_at timestamp DEFAULT now() NOT NULL,
            updated_at timestamp DEFAULT now() NOT NULL
        )",
    )
    .statement()
    .await?;
    tx.query("CREATE INDEX timesheet_setups_org_idx ON timesheet_setups (org_id)")
        .statement()
        .await?;

    tx.query(
        "CREATE TABLE timesheets (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            setup_id uuid NOT NULL REFERENCES timesheet_setups (id) ON DELETE CASCADE,
            org_id uuid NOT NULL,
            period_start date NOT NULL,
            period_end date NOT NULL,
            revision integer DEFAULT 1 NOT NULL,
            status text DEFAULT 'draft' NOT NULL CHECK (status IN ('draft', 'submitted', 'queried', 'approved')),
            entries jsonb DEFAULT '[]'::jsonb NOT NULL,
            notes_encrypted text,
            total double precision DEFAULT 0 NOT NULL,
            submitted_at timestamp,
            approved_at timestamp,
            created_at timestamp DEFAULT now() NOT NULL,
            updated_at timestamp DEFAULT now() NOT NULL,
            UNIQUE (setup_id, period_end, revision)
        )",
    )
    .statement()
    .await?;
    tx.query("CREATE INDEX timesheets_org_status_idx ON timesheets (org_id, status)")
        .statement()
        .await?;

    tx.query(
        "CREATE TABLE timesheet_approvals (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            timesheet_id uuid NOT NULL REFERENCES timesheets (id) ON DELETE CASCADE,
            token_hash text NOT NULL UNIQUE,
            purpose text DEFAULT 'timesheet_approval' NOT NULL CHECK (purpose IN ('timesheet_approval')),
            expires_at timestamp NOT NULL,
            revoked_at timestamp,
            decided_at timestamp,
            decision text CHECK (decision IN ('approved', 'queried')),
            comment_encrypted text,
            reminders_sent integer DEFAULT 0 NOT NULL,
            last_reminded_at timestamp,
            created_at timestamp DEFAULT now() NOT NULL
        )",
    )
    .statement()
    .await?;
    tx.query("CREATE INDEX timesheet_approvals_timesheet_idx ON timesheet_approvals (timesheet_id)")
        .statement()
        .await?;

    Ok(())
}
