use app::models::User;
use laravel::db;
use laravel::mail;
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::json;

#[laravel::test]
async fn sign_in_page_renders(app: Application) {
    app.get("/sign-in").await.assert_inertia().component("auth/SignIn");
}

#[laravel::test]
async fn seekers_sign_in_with_a_password_and_land_on_their_overview(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { email: "ada@example.com" }).await?;

    app.post("/sign-in")
        .form([("email", "ADA@example.com"), ("password", "password")])
        .await
        .assert_redirect_to("/overview")
        .assert_authenticated_as(&user);

    Ok(())
}

#[laravel::test]
async fn wrong_passwords_are_rejected(app: Application) -> laravel::Result<()> {
    create!(User::factory() { email: "ada@example.com" }).await?;

    app.post("/sign-in")
        .form([("email", "ada@example.com"), ("password", "nope")])
        .await
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn erased_accounts_cannot_sign_in(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { email: "gone@example.com" }).await?;
    let id = user.id.clone();
    let now: laravel::time::Timestamp = laravel::now().into();
    db::query!("UPDATE \"user\" SET erased_at = {now} WHERE id = {id}")
        .update()
        .await?;

    app.post("/sign-in")
        .form([("email", "gone@example.com"), ("password", "password")])
        .await
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn migrated_better_auth_passwords_still_sign_in(app: Application) -> laravel::Result<()> {
    let vectors: serde_json::Value = serde_json::from_str(include_str!("fixtures/crypto-vectors.json")).unwrap();
    let legacy = vectors["betterAuthPassword"].as_str().unwrap();
    let user = create!(User::factory() { email: "legacy@example.com" }).await?;
    let id = user.id.clone();
    db::query!("UPDATE \"user\" SET password = {legacy} WHERE id = {id}")
        .update()
        .await?;

    app.post("/sign-in")
        .form([("email", "legacy@example.com"), ("password", "correct horse battery")])
        .await
        .assert_redirect_to("/overview")
        .assert_authenticated_as(&user);

    Ok(())
}

#[laravel::test]
async fn sign_up_creates_a_seeker_and_sends_verification(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();

    app.post("/sign-up")
        .form([
            ("name", "Grace"),
            ("email", "Grace@Example.com"),
            ("password", "Correct-horse-9"),
            ("account_type", "org"),
        ])
        .await
        .assert_status(403);

    app.post("/sign-up")
        .form([
            ("name", "Grace"),
            ("email", "Grace@Example.com"),
            ("password", "Correct-horse-9"),
        ])
        .await
        .assert_redirect_to("/verify-email")
        .assert_authenticated();

    let user = User::query()
        .filter(User::email.eq("grace@example.com"))
        .first()
        .await?
        .expect("user");
    assert_eq!(user.account_type, "seeker");
    assert!(!user.email_verified);
    assert!(user.password.is_some_and(|hash| hash.as_str().starts_with("$2")));
    mail.assert_sent_where::<app::mail::Email>(|sent| {
        sent.mailable().subject == "Verify your email: Recruvault"
            && sent
                .mailable()
                .cta_url
                .as_deref()
                .is_some_and(|url| url.contains("/verify-email/"))
    });

    Ok(())
}

#[laravel::test]
async fn magic_links_sign_in_once(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let user = create!(User::factory().unverified() { email: "link@example.com" }).await?;

    app.post("/magic-link")
        .form([("email", "link@example.com")])
        .await
        .assert_redirect();

    let link = std::cell::RefCell::new(String::new());
    mail.assert_sent_where::<app::mail::Email>(|sent| {
        *link.borrow_mut() = sent.mailable().cta_url.clone().unwrap_or_default();
        sent.has_to("link@example.com")
    });
    let link = link.into_inner();
    let path = link
        .split_once("://")
        .and_then(|(_, rest)| rest.split_once('/'))
        .map(|(_, p)| format!("/{p}"))
        .unwrap();

    app.get(&path)
        .await
        .assert_redirect_to("/overview")
        .assert_authenticated_as(&user);
    let refreshed: Option<User> = User::find(user.id.clone()).await?;
    assert!(refreshed.expect("user").email_verified);

    app.get(&path).await.assert_redirect_to("/sign-in").assert_guest();

    Ok(())
}

#[laravel::test]
async fn magic_links_do_not_reveal_unknown_accounts(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();

    app.post("/magic-link")
        .form([("email", "nobody@example.com")])
        .await
        .assert_redirect();
    mail.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn vault_enrolment_unlock_and_lock(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { email: "vault@example.com" }).await?;
    let key = app::crypto::vault::generate_customer_key();

    let enrolled = app
        .post("/vault/enroll")
        .acting_as(&user)
        .json(json!({ "keyBackupAck": "yes", "keyMode": "import", "encryptionKey": key, "encryptionKeyConfirm": key }))
        .await;
    enrolled.assert_redirect_to("/overview");
    assert!(enrolled.cookie("rv_vault_wrap").is_some());

    let candidate = app::access::guards::require_candidate(Some(&user)).await?;
    assert!(
        app::crypto::keys::active_vault("candidate", candidate.candidate_account_id)
            .await?
            .is_some()
    );

    app.post("/vault/unlock")
        .acting_as(&user)
        .json(json!({ "encryptionKey": app::crypto::vault::generate_customer_key() }))
        .await
        .assert_status(422);

    app.post("/vault/unlock")
        .acting_as(&user)
        .json(json!({ "encryptionKey": key }))
        .await
        .assert_redirect_to("/overview");

    let actions: Vec<String> = app::models::AuditEvent::query()
        .get()
        .await?
        .into_iter()
        .map(|e| e.action)
        .collect();
    assert!(actions.contains(&"vault.enrolled".to_string()));
    assert!(actions.contains(&"vault.unlock_failed".to_string()));
    assert!(actions.contains(&"vault.unlocked".to_string()));

    Ok(())
}

#[laravel::test]
async fn password_reset_links_use_the_house_email(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    create!(User::factory() { email: "reset@example.com" }).await?;

    app.post("/forgot-password")
        .form([("email", "reset@example.com")])
        .await
        .assert_redirect();
    app.post("/forgot-password")
        .form([("email", "nobody@example.com")])
        .await
        .assert_redirect();

    mail.assert_sent_where::<app::mail::Email>(|sent| {
        sent.has_to("reset@example.com")
            && sent.mailable().subject == "Reset your Recruvault password"
            && sent
                .mailable()
                .cta_url
                .as_deref()
                .is_some_and(|url| url.contains("/reset-password/") && url.contains("email=reset%40example.com"))
    });
    mail.assert_sent_times::<app::mail::Email>(1);
    Ok(())
}

#[laravel::test]
async fn signing_in_returns_to_the_page_that_asked_for_it(app: Application) -> laravel::Result<()> {
    create!(User::factory() { email: "back@example.com", password: "Correct-horse-9" }).await?;
    app.post("/sign-in")
        .with_session(serde_json::json!({ "url.intended": "http://localhost:8000/verify-email/abc/def?expires=1" }))
        .form([("email", "back@example.com"), ("password", "Correct-horse-9")])
        .await
        .assert_redirect_to("/verify-email/abc/def?expires=1");
    // Another origin is never followed.
    app.post("/sign-in")
        .with_session(serde_json::json!({ "url.intended": "https://evil.example/steal" }))
        .form([("email", "back@example.com"), ("password", "Correct-horse-9")])
        .await
        .assert_redirect_to("/overview");
    Ok(())
}
