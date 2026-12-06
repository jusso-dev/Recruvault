use laravel::db::AnyTransaction;

/// The platform reference data the TypeScript `db:seed` wrote: AGSVA clearance levels, current
/// as at mid-2026. Upserts by code, so an adopted install keeps its rows and gets the wording.
/// Later wording changes go in a new migration.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let levels = [
        ("baseline", "Baseline", "Access up to and including PROTECTED.", 1),
        ("nv1", "Negative Vetting 1 (NV1)", "Access up to and including SECRET.", 2),
        ("nv2", "Negative Vetting 2 (NV2)", "Access up to and including TOP SECRET.", 3),
        (
            "pv",
            "Positive Vetting (PV)",
            "Up to and including TOP SECRET, including caveated and code word information. Being phased out in favour of TS-PA.",
            4,
        ),
        (
            "tspa",
            "Top Secret-Privileged Access (TS-PA)",
            "The highest level, replacing PV. Managed by the ASIO TS-PA Vetting Authority.",
            5,
        ),
        ("none", "None", "No clearance held.", 6),
    ];

    for (code, label, description, sort_order) in levels {
        let updated = laravel::db::query!(
            tx,
            "UPDATE reference_values SET label = {label}, description = {description}, sort_order = {sort_order}
             WHERE org_id IS NULL AND category = 'clearance_level' AND code = {code}"
        )
        .update()
        .await?;
        if updated == 0 {
            laravel::db::query!(
                tx,
                "INSERT INTO reference_values (category, code, label, description, sort_order)
                 VALUES ('clearance_level', {code}, {label}, {description}, {sort_order})"
            )
            .insert()
            .await?;
        }
    }
    Ok(())
}
