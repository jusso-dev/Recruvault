use app::models::User;
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::json;

const TOKEN: &str = "bootstrap-token-for-tests-0123456789abcdef";

fn app_with_bootstrap_token() -> Application {
    app::testing::configure().with_env("BOOTSTRAP_TOKEN", TOKEN).create()
}

#[laravel::test(app = app_with_bootstrap_token)]
async fn an_unlocked_owner_sees_their_dashboard(app: Application) -> laravel::Result<()> {
    let owner = create!(User::factory() { email: "owner@acme.test" }).await?;
    let key = app::crypto::vault::generate_customer_key();
    let setup = app
        .post("/setup")
        .acting_as(&owner)
        .json(json!({
            "organisationName": "Acme Talent", "bootstrapToken": TOKEN,
            "keyBackupAck": "yes", "keyMode": "import", "encryptionKey": key, "encryptionKeyConfirm": key,
        }))
        .await;
    setup.assert_redirect_to("/dashboard");
    let owner = User::find(owner.id.clone()).await?.expect("owner");

    app.get("/dashboard")
        .acting_as(&owner)
        .with_cookies_from(&setup)
        .await
        .assert_inertia()
        .component("dashboard/Index")
        .equals("orgName", "Acme Talent")
        .equals("shell.workspaceName", "Acme Talent")
        .equals("metrics.activeRoles", 0)
        .has("shell.nav");

    Ok(())
}

#[laravel::test]
async fn guarded_pages_send_visitors_to_the_step_that_fixes_them(app: Application) -> laravel::Result<()> {
    app.get("/dashboard").await.assert_redirect_to("/sign-in");

    let unverified = create!(User::factory().org().unverified() { email: "new@acme.test" }).await?;
    app.get("/dashboard")
        .acting_as(&unverified)
        .await
        .assert_redirect_to("/verify-email");

    let orphan = create!(User::factory().org() { email: "orphan@acme.test" }).await?;
    app.get("/dashboard")
        .acting_as(&orphan)
        .await
        .assert_redirect_to("/onboarding");
    Ok(())
}

async fn unlocked_owner(app: &Application) -> laravel::Result<(User, laravel::testing::TestResponse)> {
    let owner = create!(User::factory() { email: "owner@acme.test" }).await?;
    let key = app::crypto::vault::generate_customer_key();
    let setup = app
        .post("/setup")
        .acting_as(&owner)
        .json(json!({
            "organisationName": "Acme Talent", "bootstrapToken": TOKEN,
            "keyBackupAck": "yes", "keyMode": "import", "encryptionKey": key, "encryptionKeyConfirm": key,
        }))
        .await;
    setup.assert_redirect_to("/dashboard");
    Ok((User::find(owner.id.clone()).await?.expect("owner"), setup))
}

#[laravel::test(app = app_with_bootstrap_token)]
async fn a_recruiter_creates_a_role_and_sends_a_link(app: Application) -> laravel::Result<()> {
    let queue = laravel::queue::fake();
    let (owner, unlocked) = unlocked_owner(&app).await?;

    app.get("/dashboard/requests/new")
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .component("dashboard/roles/Create")
        .has("roleFields");

    app.post("/dashboard/requests")
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .form(&[
            ("title", "Cleared analyst"),
            ("skills", "rust, azure"),
            ("fields[]", "resume"),
            ("saveAsTemplate", "on"),
        ])
        .await
        .assert_redirect();
    let role = app::models::JobRequest::query().first().await?.expect("role");
    assert_eq!(role.skills.0, vec!["rust".to_owned(), "azure".to_owned()]);

    app.get(&format!("/dashboard/requests/{}", role.id))
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .component("dashboard/roles/Show")
        .equals("role.title", "Cleared analyst");

    app.post(&format!("/dashboard/requests/{}/links", role.id))
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .form(&[("recipient_email", "Jane@Example.com")])
        .await
        .assert_redirect();
    queue.assert_pushed::<app::jobs::DeliverRequest>();

    let token: laravel::str::Uuid = laravel::db::query!("SELECT id FROM access_tokens LIMIT 1")
        .scalar()
        .await?
        .expect("token");
    app.delete(&format!("/dashboard/links/{token}"))
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_redirect();
    let revoked: Option<bool> =
        laravel::db::query!("SELECT revoked_at IS NOT NULL FROM access_tokens WHERE id = {token}")
            .scalar()
            .await?;
    assert_eq!(revoked, Some(true));
    Ok(())
}
