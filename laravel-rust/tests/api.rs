use app::access::guards::{require_candidate, resolve_org_user};
use app::api::keys::{self, Owner};
use app::crypto::keys::{self as crypto_keys, NewVault};
use app::crypto::vault::random_bytes;
use app::models::{Membership, OrgRole, Organisation, User};
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::SignedDuration;
use serde_json::json;

struct Tenant {
    owner: User,
    key: String,
    key_id: laravel::str::Uuid,
}

async fn tenant(slug: &str, role: OrgRole, scopes: &[&str]) -> laravel::Result<Tenant> {
    let owner = create!(User::factory().org() { email: format!("{slug}@example.com") }).await?;
    let org = create!(Organisation { name: slug, slug: slug }).await?;
    let (org_id, user_id) = (org.id, owner.id.clone());
    create!(Membership {
        org_id,
        user_id: &user_id,
        role
    })
    .await?;

    let crk = random_bytes::<32>().to_vec();
    let vault = crypto_keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;
    let scopes: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
    let issued = keys::issue(
        Owner::Organisation,
        org.id,
        &owner.id,
        "agent",
        &scopes,
        30,
        &crk,
        vault.id,
        None,
    )
    .await?;

    Ok(Tenant {
        owner,
        key: issued.key,
        key_id: issued.id,
    })
}

#[laravel::test]
async fn the_api_is_explicit_about_scopes(app: Application) -> laravel::Result<()> {
    let acme = tenant("acme", OrgRole::Owner, &["roles:read", "roles:write"]).await?;

    app.post("/api/v1/requests")
        .token(&acme.key)
        .json(json!({ "title": "Cleared analyst", "skills": ["rust"] }))
        .await
        .assert_status(201);

    let listed = app.get("/api/v1/requests").token(&acme.key).await;
    listed.assert_ok();
    assert_eq!(listed.json()["requests"].as_array().map(Vec::len), Some(1));

    app.post("/api/v1/match")
        .token(&acme.key)
        .json(json!({ "skills": ["rust"] }))
        .await
        .assert_status(403)
        .assert_json_path(
            "error",
            "This API key does not include the required scope (match:read).",
        );

    app.get("/api/v1/requests")
        .token("rv_not-a-real-key")
        .await
        .assert_status(401);
    app.get("/api/v1/requests")
        .token("not-even-prefixed")
        .await
        .assert_status(401);

    let described = app.get("/api/v1/me/key").token(&acme.key).await;
    described.assert_ok();
    assert_eq!(described.json()["key"]["kind"], "organisation");
    assert!(!described.text().contains(&acme.key));

    let _ = acme.owner;
    Ok(())
}

#[laravel::test]
async fn tenants_cannot_see_each_others_roles(app: Application) -> laravel::Result<()> {
    let acme = tenant("acme-a", OrgRole::Owner, &["roles:read", "roles:write"]).await?;
    let globex = tenant("globex", OrgRole::Owner, &["roles:read"]).await?;

    let created = app
        .post("/api/v1/requests")
        .token(&acme.key)
        .json(json!({ "title": "Secret role" }))
        .await;
    let id = created.json()["id"].as_str().expect("id").to_owned();

    app.get(format!("/api/v1/requests/{id}"))
        .token(&globex.key)
        .await
        .assert_status(404);
    app.get(format!("/api/v1/requests/{id}"))
        .token(&acme.key)
        .await
        .assert_ok();
    let theirs = app.get("/api/v1/requests").token(&globex.key).await;
    assert_eq!(theirs.json()["requests"].as_array().map(Vec::len), Some(0));

    Ok(())
}

#[laravel::test]
async fn revoked_keys_and_removed_members_stop_working(app: Application) -> laravel::Result<()> {
    let acme = tenant("acme-r", OrgRole::Owner, &["roles:read"]).await?;
    app.get("/api/v1/requests").token(&acme.key).await.assert_ok();

    let ctx = resolve_org_user(Some(&acme.owner), None).await.expect("ctx");
    keys::revoke_org_key(&ctx, acme.key_id).await?;
    app.get("/api/v1/requests").token(&acme.key).await.assert_status(401);

    let recruiter = tenant("acme-m", OrgRole::Recruiter, &["roles:read"]).await?;
    let user_id = recruiter.owner.id.clone();
    db::query!("DELETE FROM memberships WHERE user_id = {user_id}")
        .delete()
        .await?;
    app.get("/api/v1/requests")
        .token(&recruiter.key)
        .await
        .assert_status(401);

    Ok(())
}

#[laravel::test]
async fn job_seeker_keys_reach_only_their_own_record(app: Application) -> laravel::Result<()> {
    let seeker = create!(User::factory() { email: "seeker@example.com" }).await?;
    let ctx = require_candidate(Some(&seeker)).await?;
    let crk = random_bytes::<32>().to_vec();
    let vault = crypto_keys::insert_vault_key(NewVault::active("candidate", ctx.candidate_account_id, &crk)).await?;
    let scopes = vec!["profile:read".to_string(), "profile:write".to_string()];
    let issued = keys::issue(
        Owner::Candidate,
        ctx.candidate_account_id,
        &seeker.id,
        "agent",
        &scopes,
        30,
        &crk,
        vault.id,
        None,
    )
    .await?;

    app.patch("/api/v1/me/profile")
        .token(&issued.key)
        .json(json!({ "discoverable": true, "clearanceLevel": "nv1", "skills": ["rust"] }))
        .await
        .assert_ok();
    app.patch("/api/v1/me/profile")
        .token(&issued.key)
        .json(json!({ "citizenship": "AU" }))
        .await
        .assert_status(400);
    app.get("/api/v1/requests").token(&issued.key).await.assert_status(401);
    app.get("/api/v1/me/applications")
        .token(&issued.key)
        .await
        .assert_status(403);

    let profile = app.get("/api/v1/me/profile").token(&issued.key).await;
    assert_eq!(profile.json()["profile"]["clearanceLevel"], "nv1");

    Ok(())
}

#[laravel::test]
async fn health_reports_readiness(app: Application) {
    let response = app.get("/api/health").await;
    assert_eq!(response.json()["database"], "ok");
    assert_eq!(response.json()["jobs"], "ok");
    assert_eq!(response.json()["check"], "readiness");
}

#[laravel::test]
async fn health_flags_only_stale_unreserved_jobs_as_backlog(app: Application) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let fresh = now.checked_sub(SignedDuration::from_mins(5)).expect("fresh timestamp");
    let stale = now.checked_sub(SignedDuration::from_mins(20)).expect("stale timestamp");
    let reserved = now
        .checked_sub(SignedDuration::from_mins(1))
        .expect("reserved timestamp");

    let payload = "{}";

    // Recent unreserved jobs and stale jobs already reserved by a worker do not indicate a backlog.
    db::query!(
        "INSERT INTO jobs (queue, payload, attempts, reserved_at, available_at, created_at)
         VALUES ('default', {payload}, 0, NULL, {fresh}, {fresh}),
                ('default', {payload}, 1, {reserved}, {stale}, {stale})"
    )
    .insert()
    .await?;

    let healthy = app.get("/api/health").await;
    assert_eq!(healthy.json()["database"], "ok");
    assert_eq!(healthy.json()["jobs"], "ok");

    // An unreserved job older than the stale window triggers backlog status.
    db::query!(
        "INSERT INTO jobs (queue, payload, attempts, reserved_at, available_at, created_at)
         VALUES ('default', {payload}, 0, NULL, {stale}, {stale})"
    )
    .insert()
    .await?;

    let degraded = app.get("/api/health").await;
    assert_eq!(degraded.json()["database"], "ok");
    assert_eq!(degraded.json()["jobs"], "backlog");
    assert_ne!(degraded.json()["status"], "ok");

    Ok(())
}

#[laravel::test]
async fn the_recruiter_report_needs_its_scope(app: Application) -> laravel::Result<()> {
    let reader = tenant("reports", OrgRole::Owner, &["reports:read", "roles:write"]).await?;
    let other = tenant("noreports", OrgRole::Owner, &["roles:read"]).await?;

    app.post("/api/v1/requests")
        .token(&reader.key)
        .json(json!({ "title": "Analyst", "skills": [] }))
        .await
        .assert_status(201);

    let report = app.get("/api/v1/reports/recruiter").token(&reader.key).await;
    report.assert_ok();
    let body = report.json();
    assert_eq!(body["organisation"]["name"], "reports");
    assert_eq!(body["rolePipeline"].as_array().map(Vec::len), Some(1));
    assert_eq!(body["summary"]["totalApplications"], 0);

    app.get("/api/v1/reports/recruiter")
        .token(&other.key)
        .await
        .assert_status(403);
    Ok(())
}

#[laravel::test]
async fn browser_sessions_reach_v1_only_with_an_unlocked_vault(app: Application) -> laravel::Result<()> {
    let acme = tenant("sessions", OrgRole::Owner, &["roles:read"]).await?;
    app.get("/api/v1/requests")
        .await
        .assert_status(401)
        .assert_json_path("error", "Sign in required.");
    // Signed in but locked: the session holds no customer key.
    app.get("/api/v1/requests")
        .acting_as(&acme.owner)
        .await
        .assert_status(403);
    app.get("/api/v1/me/profile").await.assert_status(401);
    Ok(())
}

#[laravel::test]
async fn an_unlocked_browser_session_reaches_v1(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory().org() { email: "browser@example.com" }).await?;
    let org = create!(Organisation {
        name: "browser",
        slug: "browser"
    })
    .await?;
    let (org_id, user_id) = (org.id, user.id.clone());
    create!(Membership {
        org_id,
        user_id: &user_id,
        role: OrgRole::Owner
    })
    .await?;
    let key = app::crypto::vault::generate_customer_key();
    let crk = app::crypto::vault::parse_customer_key(&key).expect("key").to_vec();
    crypto_keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;

    let unlocked = app
        .post("/vault/unlock")
        .acting_as(&user)
        .json(json!({ "encryptionKey": key }))
        .await;
    unlocked.assert_redirect();
    app.get("/api/v1/requests")
        .acting_as(&user)
        .with_cookies_from(&unlocked)
        .await
        .assert_ok();
    Ok(())
}

#[laravel::test]
async fn signed_in_sessions_need_csrf_on_v1_writes(app: Application) -> laravel::Result<()> {
    let acme = tenant("csrf", OrgRole::Owner, &["roles:write"]).await?;
    app.post("/api/v1/requests")
        .json(json!({ "title": "x" }))
        .await
        .assert_status(401);
    app.post("/api/v1/requests")
        .acting_as(&acme.owner)
        .header("Sec-Fetch-Site", "cross-site")
        .json(json!({ "title": "x" }))
        .await
        .assert_status(419);
    Ok(())
}
