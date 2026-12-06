use laravel::db::AnyTransaction;

/// Organisations that existed before the courtesy guarantee keep it off until an owner or admin
/// turns it on, so nobody's candidates or reviewers suddenly start getting email.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    crate::domain::courtesy::keep_off_for_existing_organisations(tx).await
}
