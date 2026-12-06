use laravel::db::AnyTransaction;

/// The candidate courtesy guarantee: per-organisation settings, a per-submission log of every
/// courtesy email and reviewer nudge, and reviewers' recommendations. A missing settings row
/// means the defaults, so organisations created from now on have the guarantee switched on.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query(
        "CREATE TABLE courtesy_settings (
            org_id uuid PRIMARY KEY REFERENCES organisations(id) ON DELETE CASCADE,
            enabled boolean NOT NULL DEFAULT true,
            candidate_deadline_days integer NOT NULL DEFAULT 10 CHECK (candidate_deadline_days BETWEEN 1 AND 60),
            reviewer_deadline_days integer NOT NULL DEFAULT 3 CHECK (reviewer_deadline_days BETWEEN 1 AND 30),
            in_progress_template text,
            not_progressing_template text,
            updated_by text,
            updated_at timestamp NOT NULL DEFAULT now()
        )",
    )
    .statement()
    .await?;

    tx.query(
        "CREATE TABLE courtesy_messages (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
            org_id uuid NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            submission_id uuid NOT NULL REFERENCES submissions(id) ON DELETE CASCADE,
            kind text NOT NULL CHECK (kind IN ('in_progress', 'not_progressing', 'reviewer_nudge')),
            status text NOT NULL DEFAULT 'scheduled' CHECK (status IN ('scheduled', 'sent', 'suppressed', 'cancelled')),
            reviewer_user_id text REFERENCES \"user\"(id) ON DELETE CASCADE,
            send_after timestamp NOT NULL,
            sent_at timestamp,
            created_by text,
            created_at timestamp NOT NULL DEFAULT now()
        )",
    )
    .statement()
    .await?;
    tx.query(
        "CREATE UNIQUE INDEX courtesy_messages_one_scheduled_idx
         ON courtesy_messages (submission_id, kind, COALESCE(reviewer_user_id, '')) WHERE status = 'scheduled'",
    )
    .statement()
    .await?;
    tx.query("CREATE INDEX courtesy_messages_due_idx ON courtesy_messages (send_after) WHERE status = 'scheduled'")
        .statement()
        .await?;
    tx.query("CREATE INDEX courtesy_messages_submission_idx ON courtesy_messages (submission_id, kind)")
        .statement()
        .await?;

    tx.query(
        "CREATE TABLE reviewer_feedback (
            id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
            org_id uuid NOT NULL REFERENCES organisations(id) ON DELETE CASCADE,
            submission_id uuid NOT NULL REFERENCES submissions(id) ON DELETE CASCADE,
            user_id text NOT NULL REFERENCES \"user\"(id) ON DELETE CASCADE,
            recommendation text NOT NULL CHECK (recommendation IN ('recommend', 'do_not_recommend')),
            note_encrypted text,
            dek_id uuid,
            created_at timestamp NOT NULL DEFAULT now(),
            updated_at timestamp NOT NULL DEFAULT now(),
            UNIQUE (submission_id, user_id)
        )",
    )
    .statement()
    .await?;

    tx.query("ALTER TABLE submission_shares ADD COLUMN first_viewed_at timestamp")
        .statement()
        .await?;

    Ok(())
}
