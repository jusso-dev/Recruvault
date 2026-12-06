use app::backups::{archive, dump_tables, restore};
use app::models::User;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn a_dump_restores_into_an_emptied_database(_app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { email: "backup@example.com" }).await?;

    let tables = dump_tables().await?;
    assert!(tables.iter().all(|(t, _)| t != "sessions" && t != "migrations"));
    let users = &tables.iter().find(|(t, _)| t == "user").expect("user table").1;
    assert!(
        users[0]["created_at"]["$date"]
            .as_str()
            .is_some_and(|d| d.ends_with('Z'))
    );

    let key = archive::generate_key();
    let sealed = archive::seal(&key, &archive::build("2026-12-06T00:00:00.000Z", &tables, &[])?)?;
    let contents = restore::open(&sealed, &archive::encode_key(&key))?;

    let refused = restore::into_database(&contents, false).await;
    assert!(refused.is_err_and(|e| e.to_string().contains("not empty")));

    let report = restore::into_database(&contents, true).await?;
    assert!(report.tables.iter().any(|(t, n)| t == "user" && *n == 1));
    let id = user.id.clone();
    let restored: Option<String> = db::query!("SELECT email FROM \"user\" WHERE id = {id}")
        .scalar()
        .await?;
    assert_eq!(restored.as_deref(), Some("backup@example.com"));
    Ok(())
}

#[laravel::test]
async fn a_wrong_key_cannot_open_an_archive(_app: Application) -> laravel::Result<()> {
    let sealed = archive::seal(&archive::generate_key(), &archive::build("x", &[], &[])?)?;
    assert!(restore::open(&sealed, &archive::encode_key(&archive::generate_key())).is_err());
    Ok(())
}
