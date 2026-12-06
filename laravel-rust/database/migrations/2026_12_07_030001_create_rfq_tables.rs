use laravel::db::AnyTransaction;

/// BuyICT RFQ response workspace: RFQ details 1:1 with a role, per-criterion responses and the
/// pricing pack per candidate, and the organisation's reusable answer library. Response and
/// library text is field-encrypted like other candidate content; money is integer cents.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(
        "CREATE TABLE rfq_details (
            request_id uuid PRIMARY KEY REFERENCES requests (id) ON DELETE CASCADE,
            org_id uuid NOT NULL REFERENCES organisations (id) ON DELETE CASCADE,
            is_rfq boolean NOT NULL DEFAULT true,
            buyer_agency text,
            closes_at timestamp,
            max_candidates integer NOT NULL DEFAULT 1 CHECK (max_candidates BETWEEN 1 AND 20),
            aps_level text,
            clearance text,
            hours_term text,
            criteria jsonb NOT NULL DEFAULT '[]',
            created_at timestamp NOT NULL DEFAULT now(),
            updated_at timestamp NOT NULL DEFAULT now()
        );
        CREATE INDEX rfq_details_org_closes_idx ON rfq_details (org_id, closes_at);

        CREATE TABLE rfq_responses (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
            org_id uuid NOT NULL REFERENCES organisations (id) ON DELETE CASCADE,
            submission_id uuid NOT NULL REFERENCES submissions (id) ON DELETE CASCADE,
            criterion_id uuid NOT NULL,
            body_encrypted text NOT NULL,
            dek_id uuid NOT NULL,
            word_count integer NOT NULL DEFAULT 0,
            authorship text NOT NULL DEFAULT 'human' CHECK (authorship IN ('human', 'ai_assisted')),
            state text NOT NULL DEFAULT 'draft' CHECK (state IN ('draft', 'final')),
            signed_off_by text,
            signed_off_name text,
            signed_off_at timestamp,
            updated_by text NOT NULL,
            created_at timestamp NOT NULL DEFAULT now(),
            updated_at timestamp NOT NULL DEFAULT now(),
            UNIQUE (submission_id, criterion_id),
            CHECK (state = 'draft' OR (signed_off_by IS NOT NULL AND signed_off_name IS NOT NULL AND signed_off_at IS NOT NULL))
        );

        CREATE TABLE rfq_answers (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
            org_id uuid NOT NULL REFERENCES organisations (id) ON DELETE CASCADE,
            title text NOT NULL,
            tags jsonb NOT NULL DEFAULT '[]',
            body_encrypted text NOT NULL,
            dek_id uuid NOT NULL,
            created_by text NOT NULL,
            created_at timestamp NOT NULL DEFAULT now()
        );
        CREATE INDEX rfq_answers_org_idx ON rfq_answers (org_id, created_at);

        CREATE TABLE rfq_pricing (
            submission_id uuid PRIMARY KEY REFERENCES submissions (id) ON DELETE CASCADE,
            org_id uuid NOT NULL REFERENCES organisations (id) ON DELETE CASCADE,
            pay_rate_cents bigint NOT NULL CHECK (pay_rate_cents >= 0),
            rate_unit text NOT NULL DEFAULT 'hour' CHECK (rate_unit IN ('hour', 'day')),
            margin_kind text NOT NULL CHECK (margin_kind IN ('percent', 'amount')),
            margin_value bigint NOT NULL CHECK (margin_value >= 0),
            charge_rate_cents bigint NOT NULL CHECK (charge_rate_cents >= pay_rate_cents),
            gst_note text,
            engagement_end date,
            shared_with_candidate_at timestamp,
            updated_by text NOT NULL,
            created_at timestamp NOT NULL DEFAULT now(),
            updated_at timestamp NOT NULL DEFAULT now()
        );",
    )
    .unprepared()
    .await?;

    Ok(())
}
