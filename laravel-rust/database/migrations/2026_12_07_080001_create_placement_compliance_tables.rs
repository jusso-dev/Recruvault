use laravel::db::AnyTransaction;

/// Placement compliance records: one per placed application, the organisation's state labour hire
/// licence register, and each contract placement's scheduled margin step-downs. Money is integer
/// cents and percentages are basis points, so nothing rounds through floating point.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(
        "CREATE TABLE labour_hire_licences (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            org_id uuid NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            state text NOT NULL CHECK (state IN ('nsw', 'vic', 'qld', 'sa', 'wa', 'tas', 'nt', 'act')),
            licence_number text NOT NULL,
            expires_on date NOT NULL,
            reminded_days integer,
            created_at timestamp DEFAULT now() NOT NULL,
            updated_at timestamp DEFAULT now() NOT NULL,
            CONSTRAINT labour_hire_licences_org_state_unique UNIQUE (org_id, state)
        );

        CREATE TABLE placements (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            org_id uuid NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            submission_id uuid NOT NULL REFERENCES submissions(id) ON DELETE CASCADE,
            engagement_type text CHECK (engagement_type IN ('payg_labour_hire', 'contractor_own_company', 'contractor_umbrella', 'permanent')),
            start_date date,
            end_date date,
            work_state text CHECK (work_state IN ('nsw', 'vic', 'qld', 'sa', 'wa', 'tas', 'nt', 'act')),
            labour_hire_licence text,
            sjsp_applies text DEFAULT 'unknown' NOT NULL CHECK (sjsp_applies IN ('yes', 'no', 'unknown')),
            sjsp_order_ref text,
            rate_unit text CHECK (rate_unit IN ('hour', 'day')),
            pay_rate_cents bigint CHECK (pay_rate_cents >= 0),
            charge_rate_cents bigint CHECK (charge_rate_cents >= 0),
            salary_cents bigint CHECK (salary_cents >= 0),
            fee_basis_points integer CHECK (fee_basis_points BETWEEN 0 AND 10000),
            shared_with_candidate_at timestamp,
            created_at timestamp DEFAULT now() NOT NULL,
            updated_at timestamp DEFAULT now() NOT NULL,
            CONSTRAINT placements_submission_unique UNIQUE (submission_id)
        );
        CREATE INDEX placements_org_idx ON placements (org_id);

        CREATE TABLE placement_margin_steps (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            placement_id uuid NOT NULL REFERENCES placements(id) ON DELETE CASCADE,
            effective_on date NOT NULL,
            margin_basis_points integer NOT NULL CHECK (margin_basis_points BETWEEN 0 AND 10000),
            status text DEFAULT 'scheduled' NOT NULL CHECK (status IN ('scheduled', 'applied', 'overdue')),
            reminded_before_at timestamp,
            reminded_on_day_at timestamp,
            applied_at timestamp,
            applied_by text,
            created_at timestamp DEFAULT now() NOT NULL,
            updated_at timestamp DEFAULT now() NOT NULL
        );
        CREATE INDEX placement_margin_steps_placement_idx ON placement_margin_steps (placement_id);
        CREATE INDEX placement_margin_steps_due_idx ON placement_margin_steps (status, effective_on);",
    )
    .unprepared()
    .await?;

    Ok(())
}
