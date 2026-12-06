use app::models::{DiscoveryProfile, JobRequest, Membership, OrgRole, Organisation, RequestStatus, User};
use laravel::db::{self, Json};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn models_round_trip_against_the_adopted_schema(_app: Application) -> laravel::Result<()> {
    db::query!("INSERT INTO \"user\" (id, name, email) VALUES ('u1', 'Ada', 'ada@example.com')")
        .insert()
        .await?;

    let org = create!(Organisation {
        name: "Acme",
        slug: "acme"
    })
    .await?;
    let org_id = org.id;

    create!(Membership {
        org_id,
        user_id: "u1",
        role: OrgRole::Owner
    })
    .await?;
    let role = create!(JobRequest {
        org_id,
        created_by: "u1",
        title: "Cleared analyst",
        skills: Json(vec!["sql".to_string()]),
    })
    .await?;

    let user = User::find("u1".to_string()).await?.expect("user");
    let member = Membership::query()
        .filter(Membership::org_id.eq(org_id))
        .first()
        .await?
        .expect("membership");
    let role = JobRequest::find(role.id).await?.expect("role");

    assert_eq!(user.account_type, "seeker");
    assert_eq!(member.role, OrgRole::Owner);
    assert_eq!(role.status, RequestStatus::Draft);
    assert_eq!(role.skills.0, vec!["sql".to_string()]);
    assert_eq!(org.retention_days, 90);

    Ok(())
}

#[laravel::test]
async fn enum_checks_reject_unknown_values(_app: Application) -> laravel::Result<()> {
    let inserted =
        db::query!("INSERT INTO memberships (org_id, user_id, role) VALUES (gen_random_uuid(), 'x', 'superuser')")
            .insert()
            .await;

    assert!(inserted.is_err());

    Ok(())
}

#[laravel::test]
async fn string_keyed_models_load(_app: Application) -> laravel::Result<()> {
    assert!(DiscoveryProfile::query().get().await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn migrations_seed_the_clearance_levels(_app: Application) -> laravel::Result<()> {
    let codes: Vec<String> = laravel::db::query!(
        "SELECT code FROM reference_values WHERE org_id IS NULL AND category = 'clearance_level' ORDER BY sort_order"
    )
    .select()
    .await?
    .iter()
    .filter_map(|r| r.try_get("code").ok())
    .collect();
    assert_eq!(codes, ["baseline", "nv1", "nv2", "pv", "tspa", "none"]);
    Ok(())
}
