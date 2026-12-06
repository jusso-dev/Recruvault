use laravel::db::AnyTransaction;

/// Reference checks: the recruiter's request for one application, the referees the candidate
/// nominates with consent, and each organisation's questionnaire. Referee links are access
/// tokens with their own purpose, and referee consent joins the consent ledger.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let statements = [
        "ALTER TABLE access_tokens DROP CONSTRAINT IF EXISTS access_tokens_purpose_check",
        "ALTER TABLE access_tokens ADD CONSTRAINT access_tokens_purpose_check CHECK (purpose IN ('request_link', 'referee_link'))",
        "ALTER TABLE consents DROP CONSTRAINT IF EXISTS consents_type_check",
        "ALTER TABLE consents ADD CONSTRAINT consents_type_check CHECK (type IN ('collection', 'nda', 'referee'))",
        "CREATE TABLE reference_requests (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            submission_id uuid NOT NULL REFERENCES submissions(id) ON DELETE CASCADE,
            org_id uuid NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            requested_by text NOT NULL,
            created_at timestamp DEFAULT now() NOT NULL,
            CONSTRAINT reference_requests_submission_unique UNIQUE (submission_id)
        )",
        "CREATE INDEX reference_requests_org_idx ON reference_requests (org_id)",
        "CREATE TABLE referees (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
            submission_id uuid NOT NULL REFERENCES submissions(id) ON DELETE CASCADE,
            org_id uuid NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            candidate_account_id uuid REFERENCES candidate_accounts(id) ON DELETE SET NULL,
            access_token_id uuid REFERENCES access_tokens(id) ON DELETE SET NULL,
            name text NOT NULL,
            relationship text NOT NULL,
            organisation text NOT NULL,
            contact_encrypted text,
            contact_dek_id uuid,
            flags jsonb DEFAULT '[]'::jsonb NOT NULL,
            questions jsonb DEFAULT '[]'::jsonb NOT NULL,
            status text DEFAULT 'requested' NOT NULL,
            consent_notice_version text NOT NULL,
            consented_at timestamp DEFAULT now() NOT NULL,
            reminders_sent integer DEFAULT 0 NOT NULL,
            last_reminded_at timestamp,
            opened_at timestamp,
            verified_at timestamp,
            responded_at timestamp,
            declined_at timestamp,
            withdrawn_at timestamp,
            response_encrypted text,
            response_dek_id uuid,
            purged_at timestamp,
            created_at timestamp DEFAULT now() NOT NULL,
            updated_at timestamp DEFAULT now() NOT NULL,
            CONSTRAINT referees_status_check CHECK (status IN ('requested', 'opened', 'verified', 'responded', 'declined', 'withdrawn'))
        )",
        "CREATE INDEX referees_submission_idx ON referees (submission_id)",
        "CREATE INDEX referees_org_idx ON referees (org_id)",
        "CREATE UNIQUE INDEX referees_access_token_idx ON referees (access_token_id)",
        "CREATE TABLE reference_templates (
            org_id uuid PRIMARY KEY NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            questions jsonb NOT NULL,
            updated_by text NOT NULL,
            updated_at timestamp DEFAULT now() NOT NULL
        )",
    ];

    for statement in statements {
        tx.query(statement).statement().await?;
    }
    Ok(())
}
