use laravel::db::AnyTransaction;
use laravel::db::sqlx::AssertSqlSafe;

/// Laravel binds enum values as text, which PostgreSQL won't cast to a native enum type. Each
/// column becomes text with a check constraint holding the same values...
const COLUMNS: &[(&str, &str, &str)] = &[
    ("access_tokens", "purpose", "token_purpose"),
    ("audit_events", "actor_type", "actor_type"),
    ("consents", "type", "consent_type"),
    ("deliveries", "channel", "delivery_channel"),
    ("deliveries", "status", "delivery_status"),
    ("documents", "kind", "document_kind"),
    ("documents", "scan_status", "scan_status"),
    ("memberships", "role", "org_role"),
    ("org_invitations", "role", "org_role"),
    ("organisations", "sending_mode", "sending_mode"),
    ("request_fields", "type", "field_type"),
    ("requests", "jd_view_mode", "jd_view_mode"),
    ("requests", "nda_view_mode", "jd_view_mode"),
    ("requests", "status", "request_status"),
    ("submissions", "status", "submission_status"),
    ("wallet_documents", "scan_status", "scan_status"),
];

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.query("DROP INDEX public.submissions_draft_unique_idx").statement().await?;

    for (table, column, enum_type) in COLUMNS {
        let sql = format!(
            r#"DO $$
DECLARE
    old_default text;
    allowed text;
BEGIN
    SELECT pg_get_expr(d.adbin, d.adrelid) INTO old_default
    FROM pg_attrdef d
    JOIN pg_attribute a ON a.attrelid = d.adrelid AND a.attnum = d.adnum
    WHERE d.adrelid = 'public."{table}"'::regclass AND a.attname = '{column}';

    SELECT string_agg(quote_literal(enumlabel), ', ' ORDER BY enumsortorder) INTO allowed
    FROM pg_enum WHERE enumtypid = 'public."{enum_type}"'::regtype;

    ALTER TABLE public."{table}" ALTER COLUMN "{column}" DROP DEFAULT;
    ALTER TABLE public."{table}" ALTER COLUMN "{column}" TYPE text USING "{column}"::text;
    EXECUTE format('ALTER TABLE public.%I ADD CONSTRAINT %I CHECK (%I IN (%s))',
        '{table}', '{table}_{column}_check', '{column}', allowed);

    IF old_default IS NOT NULL THEN
        EXECUTE format('ALTER TABLE public.%I ALTER COLUMN %I SET DEFAULT %s',
            '{table}', '{column}', split_part(old_default, '::', 1));
    END IF;
END $$;"#
        );

        tx.query(AssertSqlSafe(sql)).unprepared().await?;
    }

    let mut types: Vec<&str> = COLUMNS.iter().map(|(_, _, enum_type)| *enum_type).collect();
    types.sort_unstable();
    types.dedup();

    for enum_type in types {
        tx.query(AssertSqlSafe(format!(r#"DROP TYPE public."{enum_type}""#)))
            .unprepared()
            .await?;
    }

    tx.query(
        "CREATE UNIQUE INDEX submissions_draft_unique_idx ON public.submissions (access_token_id) WHERE status = 'started'",
    )
    .statement()
    .await?;

    Ok(())
}
