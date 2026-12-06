use app::access::guards::{OrgContext, require_candidate, resolve_org_user};
use app::api::keys::{self, Owner};
use app::crypto::keys::{self as crypto_keys, NewVault};
use app::crypto::vault::random_bytes;
use app::domain::representation;
use app::domain::requests::{self, NewRequest, Recipient};
use app::domain::tokens::delivery_link_token;
use app::models::{AccessToken, Membership, OrgRole, Organisation, RepresentationConsent, Submission, User};
use laravel::db;
use laravel::mail;
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::json;

const ALL_SCOPES: [&str; 4] = ["roles:read", "roles:write", "submissions:read", "submissions:write"];

struct Agency {
    owner: User,
    org: Organisation,
    key: String,
}

impl Agency {
    async fn ctx(&self) -> OrgContext {
        resolve_org_user(Some(&self.owner), None).await.expect("org context")
    }
}

async fn agency(slug: &str, name: &str) -> laravel::Result<Agency> {
    let owner = create!(User::factory().org() { email: format!("owner@{slug}.test") }).await?;
    let org = create!(Organisation { name: name, slug: slug }).await?;
    let (org_id, user_id) = (org.id, owner.id.clone());
    create!(Membership {
        org_id,
        user_id: &user_id,
        role: OrgRole::Owner
    })
    .await?;
    let key = org_key(&owner, org.id, &ALL_SCOPES).await?;
    Ok(Agency { owner, org, key })
}

async fn org_key(user: &User, org_id: Uuid, scopes: &[&str]) -> laravel::Result<String> {
    let crk = random_bytes::<32>().to_vec();
    let vault = match crypto_keys::active_vault("organisation", org_id).await? {
        Some(vault) => vault,
        None => crypto_keys::insert_vault_key(NewVault::active("organisation", org_id, &crk)).await?,
    };
    let scopes: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
    Ok(keys::issue(
        Owner::Organisation,
        org_id,
        &user.id,
        "agent",
        &scopes,
        30,
        &crk,
        vault.id,
        None,
    )
    .await?
    .key)
}

async fn role(agency: &Agency, opportunity_ref: Option<&str>, required: bool) -> laravel::Result<Uuid> {
    requests::create(
        &agency.ctx().await,
        NewRequest {
            title: "Cleared analyst".into(),
            field_keys: vec!["clearance_id".into()],
            include_defaults: Some(false),
            opportunity_ref: opportunity_ref.map(str::to_owned),
            representation_required: required,
            ..Default::default()
        },
    )
    .await
}

fn last_code(mail: &mail::MailFake) -> String {
    mail.sent::<app::mail::Email>()
        .iter()
        .rev()
        .find_map(|sent| sent.mailable().code.clone())
        .expect("an OTP email")
}

/// Sends the role's link to `email`, verifies it, and returns the verified session and token.
async fn open_link(
    app: &Application,
    mail: &mail::MailFake,
    agency: &Agency,
    request_id: Uuid,
    email: &str,
) -> laravel::Result<(String, TestResponse, Uuid)> {
    requests::send(&agency.ctx().await, request_id, Recipient::Email(email.into()), None).await?;
    let token = AccessToken::query()
        .filter(AccessToken::request_id.eq(request_id))
        .first()
        .await?
        .expect("access token");
    let (raw, _) = delivery_link_token(token.id);

    app.post(format!("/r/{raw}/code")).await.assert_redirect();
    let code = last_code(mail);
    let verified = app
        .post(format!("/r/{raw}/verify"))
        .form([("code", code.as_str())])
        .await;
    verified.assert_redirect_to(format!("/r/{raw}/respond"));
    let field_id: Uuid = db::query!("SELECT id FROM request_fields WHERE request_id = {request_id}")
        .scalar()
        .await?
        .expect("field");
    Ok((raw, verified, field_id))
}

async fn submit(
    app: &Application,
    (raw, verified, field_id): &(String, TestResponse, Uuid),
    seeker: Option<&User>,
    extra: &[(&str, &str)],
) -> TestResponse {
    let answer = format!("answers[{field_id}]");
    let mut form = vec![(answer.as_str(), "CL-1"), ("consent", "on")];
    form.extend_from_slice(extra);
    let request = app
        .post(format!("/r/{raw}/respond"))
        .with_cookies_from(verified)
        .form(form);
    match seeker {
        Some(user) => request.acting_as(user).await,
        None => request.await,
    }
}

async fn submission_for(request_id: Uuid) -> laravel::Result<Submission> {
    Ok(Submission::query()
        .filter(Submission::request_id.eq(request_id))
        .first()
        .await?
        .expect("submission"))
}

async fn consent_for(request_id: Uuid) -> laravel::Result<RepresentationConsent> {
    Ok(RepresentationConsent::query()
        .filter(RepresentationConsent::request_id.eq(request_id))
        .first()
        .await?
        .expect("representation consent"))
}

#[laravel::test]
async fn opportunity_references_are_normalised_on_create_and_edit(app: Application) -> laravel::Result<()> {
    let acme = agency("acme", "Acme Talent").await?;

    let created = app
        .post("/api/v1/requests")
        .token(&acme.key)
        .json(json!({ "title": "Cleared analyst", "opportunityRef": "  lh-08685 " }))
        .await;
    created.assert_status(201);
    let id = created.json()["id"].as_str().expect("id").to_owned();

    let shown = app.get(format!("/api/v1/requests/{id}")).token(&acme.key).await;
    assert_eq!(shown.json()["opportunityRef"], "LH-08685");
    let listed = app.get("/api/v1/requests").token(&acme.key).await;
    assert_eq!(listed.json()["requests"][0]["opportunityRef"], "LH-08685");

    let patched = app
        .patch(format!("/api/v1/requests/{id}"))
        .token(&acme.key)
        .json(json!({ "opportunityRef": "dmp-2  ", "representationRequired": true }))
        .await;
    patched.assert_ok();
    assert_eq!(patched.json()["opportunityRef"], "DMP-2");
    assert_eq!(patched.json()["representationRequired"], true);
    assert_eq!(patched.json()["status"], "open");

    app.patch(format!("/api/v1/requests/{id}"))
        .token(&acme.key)
        .json(json!({ "opportunityRef": "<script>" }))
        .await
        .assert_status(422);
    let cleared = app
        .patch(format!("/api/v1/requests/{id}"))
        .token(&acme.key)
        .json(json!({ "opportunityRef": null }))
        .await;
    assert_eq!(cleared.json()["opportunityRef"], serde_json::Value::Null);

    let spec = app.get("/api/v1/openapi.json").await;
    assert!(spec.json()["components"]["schemas"]["RepresentationStatus"].is_object());
    Ok(())
}

#[laravel::test]
async fn a_candidate_grants_representation_through_the_secure_link(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = agency("acme", "Acme Talent").await?;
    let request_id = role(&acme, Some("LH-08685"), false).await?;
    let link = open_link(&app, &mail, &acme, request_id, "jane@example.com").await?;

    app.get(format!("/r/{}/respond", link.0))
        .with_cookies_from(&link.1)
        .await
        .assert_inertia()
        .component("links/Respond")
        .equals("representation.opportunityRef", "LH-08685")
        .equals("representation.duplicate", false);

    // The representation checkbox is its own step: collection consent alone isn't enough...
    submit(&app, &link, None, &[]).await.assert_status(422);
    submit(&app, &link, None, &[("representation", "on")])
        .await
        .assert_redirect_to(format!("/r/{}/done", link.0));

    let consent = consent_for(request_id).await?;
    assert_eq!(consent.scope, "opportunity");
    assert_eq!(consent.opportunity_ref.as_deref(), Some("LH-08685"));
    assert_eq!(consent.notice_version, representation::NOTICE_VERSION);
    assert!(consent.notice_text.contains("Acme Talent"));
    assert!(consent.revoked_at.is_none());
    assert_ne!(consent.email_hash, "jane@example.com");
    assert!(!consent.email_hash.contains('@'));

    let submission = submission_for(request_id).await?;
    let status = app
        .get(format!("/api/v1/requests/{request_id}/submissions"))
        .token(&acme.key)
        .await;
    status.assert_ok();
    assert_eq!(status.json()["submissions"][0]["representation"]["status"], "active");
    assert_eq!(status.json()["submissions"][0]["representation"]["duplicate"], false);

    app.patch(format!("/api/v1/submissions/{}", submission.id))
        .token(&acme.key)
        .json(json!({ "status": "shortlisted" }))
        .await
        .assert_ok();
    Ok(())
}

#[laravel::test]
async fn roles_without_a_reference_or_requirement_skip_representation(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = agency("acme", "Acme Talent").await?;
    let request_id = role(&acme, None, false).await?;
    let link = open_link(&app, &mail, &acme, request_id, "jane@example.com").await?;

    submit(&app, &link, None, &[]).await.assert_redirect();
    assert_eq!(RepresentationConsent::query().count().await?, 0);

    let submission = submission_for(request_id).await?;
    app.patch(format!("/api/v1/submissions/{}", submission.id))
        .token(&acme.key)
        .json(json!({ "status": "interview" }))
        .await
        .assert_ok();
    Ok(())
}

#[laravel::test]
async fn progressing_without_active_consent_is_blocked(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = agency("acme", "Acme Talent").await?;
    let request_id = role(&acme, None, true).await?;
    let link = open_link(&app, &mail, &acme, request_id, "jane@example.com").await?;
    submit(
        &app,
        &link,
        None,
        &[("representation", "on"), ("representation_expires_at", "2099-01-31")],
    )
    .await
    .assert_redirect();
    let submission = submission_for(request_id).await?;
    let consent = consent_for(request_id).await?;
    assert_eq!(consent.scope, "role");
    assert!(consent.expires_at.is_some());

    // Revoked: early stages still move, shortlist and later don't...
    let at: laravel::time::Timestamp = laravel::now().into();
    db::query!("UPDATE representation_consents SET revoked_at = {at} WHERE id = {consent.id}")
        .update()
        .await?;
    app.patch(format!("/api/v1/submissions/{}", submission.id))
        .token(&acme.key)
        .json(json!({ "status": "under_review" }))
        .await
        .assert_ok();
    let blocked = app
        .patch(format!("/api/v1/submissions/{}", submission.id))
        .token(&acme.key)
        .json(json!({ "status": "shortlisted" }))
        .await;
    blocked.assert_status(409);
    assert!(blocked.json()["error"].as_str().unwrap_or_default().contains("revoked"));
    assert_eq!(
        submission_for(request_id).await?.status,
        app::models::SubmissionStatus::UnderReview
    );

    let listed = app
        .get(format!("/api/v1/requests/{request_id}/submissions"))
        .token(&acme.key)
        .await;
    assert_eq!(listed.json()["submissions"][0]["representation"]["status"], "revoked");

    let blocks: i64 = db::query!("SELECT count(*) FROM audit_events WHERE action = 'representation.blocked'")
        .scalar()
        .await?
        .unwrap_or(0);
    assert_eq!(blocks, 1);
    Ok(())
}

#[laravel::test]
async fn an_expired_consent_blocks_progression(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = agency("acme", "Acme Talent").await?;
    let request_id = role(&acme, Some("LH-1"), false).await?;
    let link = open_link(&app, &mail, &acme, request_id, "jane@example.com").await?;
    submit(
        &app,
        &link,
        None,
        &[("representation", "on"), ("representation_expires_at", "2099-01-31")],
    )
    .await
    .assert_redirect();
    let submission = submission_for(request_id).await?;

    app.travel_to(
        "2099-02-01T00:00:00Z"
            .parse::<laravel::time::Timestamp>()
            .expect("date"),
    );
    let blocked = requests::set_submission_status(&acme.ctx().await, submission.id, "offer", false)
        .await
        .expect_err("blocked");
    assert_eq!(blocked.status().as_u16(), 409);
    assert!(blocked.to_string().contains("expired"));
    let role = app::models::JobRequest::find(request_id).await?.expect("role");
    assert_eq!(
        representation::status_for(&submission, &role).await?.status,
        representation::State::Expired
    );
    Ok(())
}

#[laravel::test]
async fn past_end_dates_are_rejected(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = agency("acme", "Acme Talent").await?;
    let request_id = role(&acme, Some("LH-1"), false).await?;
    let link = open_link(&app, &mail, &acme, request_id, "jane@example.com").await?;
    submit(
        &app,
        &link,
        None,
        &[("representation", "on"), ("representation_expires_at", "2001-01-01")],
    )
    .await
    .assert_status(422);
    assert_eq!(RepresentationConsent::query().count().await?, 0);
    Ok(())
}

#[laravel::test]
async fn a_second_agency_triggers_a_duplicate_warning_without_naming_anyone(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = agency("acme", "Acme Talent").await?;
    let globex = agency("globex", "Globex Recruiting").await?;
    let acme_role = role(&acme, Some("LH-08685"), false).await?;
    let globex_role = role(&globex, Some("lh-08685"), false).await?;

    let first = open_link(&app, &mail, &acme, acme_role, "jane@example.com").await?;
    submit(&app, &first, None, &[("representation", "on")])
        .await
        .assert_redirect();

    // Anonymous responder, matched by the keyed email hash...
    let second = open_link(&app, &mail, &globex, globex_role, "Jane@Example.com").await?;
    let page = app
        .get(format!("/r/{}/respond", second.0))
        .with_cookies_from(&second.1)
        .await;
    page.assert_inertia()
        .component("links/Respond")
        .equals("representation.duplicate", true);
    assert!(!page.text().contains("Acme"));

    // Confirming without reading the warning goes back to it; acknowledging proceeds...
    submit(&app, &second, None, &[("representation", "on")])
        .await
        .assert_status(422);
    submit(
        &app,
        &second,
        None,
        &[("representation", "on"), ("representation_duplicate_ack", "on")],
    )
    .await
    .assert_redirect_to(format!("/r/{}/done", second.0));

    let acme_consent = consent_for(acme_role).await?;
    let globex_consent = consent_for(globex_role).await?;
    assert!(acme_consent.duplicate_detected_at.is_some());
    assert!(globex_consent.duplicate_detected_at.is_some());

    // Both agencies see the badge; neither sees who the other is...
    for (agency, request_id, other) in [(&acme, acme_role, &globex), (&globex, globex_role, &acme)] {
        let listed = app
            .get(format!("/api/v1/requests/{request_id}/submissions"))
            .token(&agency.key)
            .await;
        listed.assert_ok();
        assert_eq!(listed.json()["submissions"][0]["representation"]["duplicate"], true);
        assert_eq!(listed.json()["submissions"][0]["representation"]["status"], "active");
        let text = listed.text();
        assert!(!text.contains(&other.org.name));
        assert!(!text.contains(&other.org.id.to_string()));
        assert!(!text.contains(&other.org.slug));
    }

    // The earlier agency is told only that another representation exists...
    let alerts: Vec<_> = mail
        .sent::<app::mail::Email>()
        .into_iter()
        .filter(|sent| sent.mailable().body.contains(representation::DUPLICATE_NOTICE))
        .collect();
    assert_eq!(alerts.len(), 1);
    assert!(alerts[0].has_to(&acme.owner.email));
    let alert = alerts[0].mailable();
    assert!(!alert.body.contains("Globex") && !alert.subject.contains("Globex"));
    assert!(!alert.body.contains("jane@example.com"));

    let detected: i64 =
        db::query!("SELECT count(*) FROM audit_events WHERE action = 'representation.duplicate_detected'")
            .scalar()
            .await?
            .unwrap_or(0);
    assert_eq!(detected, 2);
    Ok(())
}

#[laravel::test]
async fn signed_in_candidates_match_by_account_and_can_revoke(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = agency("acme", "Acme Talent").await?;
    let globex = agency("globex", "Globex Recruiting").await?;
    let acme_role = role(&acme, Some("DMP2-7"), false).await?;
    let globex_role = role(&globex, Some("DMP2-7"), false).await?;
    let seeker = create!(User::factory() { email: "seeker@example.com" }).await?;
    let candidate = require_candidate(Some(&seeker)).await?;
    let crk = random_bytes::<32>().to_vec();
    crypto_keys::insert_vault_key(NewVault::active("candidate", candidate.candidate_account_id, &crk)).await?;

    // Different addresses on each link, same signed-in account...
    let first = open_link(&app, &mail, &acme, acme_role, "work@example.com").await?;
    submit(&app, &first, Some(&seeker), &[("representation", "on")])
        .await
        .assert_redirect();
    assert_eq!(
        consent_for(acme_role).await?.candidate_account_id,
        Some(candidate.candidate_account_id)
    );

    let second = open_link(&app, &mail, &globex, globex_role, "home@example.com").await?;
    app.get(format!("/r/{}/respond", second.0))
        .with_cookies_from(&second.1)
        .acting_as(&seeker)
        .await
        .assert_inertia()
        .equals("representation.duplicate", true);

    let grants = representation::for_candidate(&candidate, true).await?;
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0]["orgName"], "Acme Talent");
    assert_eq!(grants[0]["opportunityRef"], "DMP2-7");
    assert_eq!(grants[0]["status"], "active");

    // Another seeker can't revoke it; the owner can, and it's audited...
    let consent = consent_for(acme_role).await?;
    let stranger = create!(User::factory() { email: "stranger@example.com" }).await?;
    let other = require_candidate(Some(&stranger)).await?;
    crypto_keys::insert_vault_key(NewVault::active("candidate", other.candidate_account_id, &crk)).await?;
    app.delete(format!("/representation-consents/{}", consent.id))
        .acting_as(&stranger)
        .await
        .assert_status(404);
    app.delete(format!("/representation-consents/{}", consent.id))
        .acting_as(&acme.owner)
        .await
        .assert_status(403);
    app.delete(format!("/representation-consents/{}", consent.id))
        .await
        .assert_redirect_to("/sign-in");
    app.delete(format!("/representation-consents/{}", consent.id))
        .acting_as(&seeker)
        .await
        .assert_redirect();
    assert!(consent_for(acme_role).await?.revoked_at.is_some());
    let revoked: i64 = db::query!("SELECT count(*) FROM audit_events WHERE action = 'representation.revoked'")
        .scalar()
        .await?
        .unwrap_or(0);
    assert_eq!(revoked, 1);

    // Once revoked, the other agency's link no longer warns...
    app.get(format!("/r/{}/respond", second.0))
        .with_cookies_from(&second.1)
        .acting_as(&seeker)
        .await
        .assert_inertia()
        .equals("representation.duplicate", false);
    Ok(())
}

#[laravel::test]
async fn link_grants_reach_a_candidate_only_once_their_email_is_verified(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = agency("acme", "Acme Talent").await?;
    let request_id = role(&acme, Some("LH-9"), false).await?;
    let link = open_link(&app, &mail, &acme, request_id, "jane@example.com").await?;
    submit(&app, &link, None, &[("representation", "on")])
        .await
        .assert_redirect();

    let seeker = create!(User::factory().unverified() { email: "jane@example.com" }).await?;
    let ctx = require_candidate(Some(&seeker)).await?;
    assert!(representation::for_candidate(&ctx, false).await?.is_empty());
    assert_eq!(representation::for_candidate(&ctx, true).await?.len(), 1);
    Ok(())
}

#[laravel::test]
async fn reviewers_and_other_tenants_cannot_touch_representation(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = agency("acme", "Acme Talent").await?;
    let globex = agency("globex", "Globex Recruiting").await?;
    let request_id = role(&acme, Some("LH-5"), false).await?;
    let link = open_link(&app, &mail, &acme, request_id, "jane@example.com").await?;
    submit(&app, &link, None, &[("representation", "on")])
        .await
        .assert_redirect();
    let submission = submission_for(request_id).await?;

    let reviewer = create!(User::factory().org() { email: "reviewer@acme.test" }).await?;
    let (org_id, user_id) = (acme.org.id, reviewer.id.clone());
    create!(Membership {
        org_id,
        user_id: &user_id,
        role: OrgRole::Reviewer
    })
    .await?;
    let reviewer_key = org_key(&reviewer, acme.org.id, &ALL_SCOPES).await?;

    app.patch(format!("/api/v1/requests/{request_id}"))
        .token(&reviewer_key)
        .json(json!({ "opportunityRef": "OTHER" }))
        .await
        .assert_status(403);
    app.patch(format!("/api/v1/submissions/{}", submission.id))
        .token(&reviewer_key)
        .json(json!({ "status": "shortlisted" }))
        .await
        .assert_status(403);
    app.patch(format!("/dashboard/requests/{request_id}/representation"))
        .acting_as(&reviewer)
        .form([("opportunity_ref", "OTHER")])
        .await
        .assert_status(403);

    app.get(format!("/api/v1/requests/{request_id}/submissions"))
        .token(&globex.key)
        .await
        .assert_status(404);
    app.patch(format!("/api/v1/requests/{request_id}"))
        .token(&globex.key)
        .json(json!({ "opportunityRef": "OTHER" }))
        .await
        .assert_status(404);
    app.patch(format!("/api/v1/submissions/{}", submission.id))
        .token(&globex.key)
        .json(json!({ "status": "shortlisted" }))
        .await
        .assert_status(404);
    app.patch(format!("/dashboard/requests/{request_id}/representation"))
        .acting_as(&globex.owner)
        .form([("opportunity_ref", "OTHER")])
        .await
        .assert_status(404);

    let role = app::models::JobRequest::find(request_id).await?.expect("role");
    assert_eq!(role.opportunity_ref.as_deref(), Some("LH-5"));

    app.patch(format!("/dashboard/requests/{request_id}/representation"))
        .acting_as(&acme.owner)
        .form([("opportunity_ref", " lh-6 "), ("representation_required", "on")])
        .await
        .assert_redirect();
    let role = app::models::JobRequest::find(request_id).await?.expect("role");
    assert_eq!(role.opportunity_ref.as_deref(), Some("LH-6"));
    assert!(role.representation_required);
    Ok(())
}

#[laravel::test]
async fn representation_audit_events_carry_no_personal_information(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = agency("acme", "Acme Talent").await?;
    let globex = agency("globex", "Globex Recruiting").await?;
    let acme_role = role(&acme, Some("LH-7"), false).await?;
    let globex_role = role(&globex, Some("LH-7"), false).await?;
    let first = open_link(&app, &mail, &acme, acme_role, "jane@example.com").await?;
    submit(&app, &first, None, &[("representation", "on")])
        .await
        .assert_redirect();
    let second = open_link(&app, &mail, &globex, globex_role, "jane@example.com").await?;
    submit(
        &app,
        &second,
        None,
        &[("representation", "on"), ("representation_duplicate_ack", "on")],
    )
    .await
    .assert_redirect();

    let rows = db::query!("SELECT actor_id, target_id, action FROM audit_events WHERE action LIKE 'representation.%'")
        .select()
        .await?;
    assert!(rows.len() >= 3);
    for row in &rows {
        for column in ["actor_id", "target_id", "action"] {
            let value: Option<String> = row.try_get(column)?;
            assert!(!value.unwrap_or_default().contains('@'));
        }
    }
    Ok(())
}

const BOOTSTRAP: &str = "bootstrap-token-for-tests-0123456789abcdef";

fn app_with_bootstrap_token() -> Application {
    app::testing::configure()
        .with_env("BOOTSTRAP_TOKEN", BOOTSTRAP)
        .create()
}

#[laravel::test(app = app_with_bootstrap_token)]
async fn the_dashboard_shows_status_and_blocks_progression(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let owner = create!(User::factory() { email: "owner@acme.test" }).await?;
    let key = app::crypto::vault::generate_customer_key();
    let unlocked = app
        .post("/setup")
        .acting_as(&owner)
        .json(json!({
            "organisationName": "Acme Talent", "bootstrapToken": BOOTSTRAP,
            "keyBackupAck": "yes", "keyMode": "import", "encryptionKey": key, "encryptionKeyConfirm": key,
        }))
        .await;
    unlocked.assert_redirect_to("/dashboard");
    let owner = User::find(owner.id.clone()).await?.expect("owner");
    let ctx = resolve_org_user(Some(&owner), None).await.expect("ctx");
    let acme = Agency {
        org: Organisation::find(ctx.org_id).await?.expect("org"),
        key: String::new(),
        owner: owner.clone(),
    };

    // Created through the form, so the reference is set in the UI...
    app.post("/dashboard/requests")
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .form([("title", "Cleared analyst"), ("fields[]", "clearance_id")])
        .await
        .assert_redirect();
    let request_id = app::models::JobRequest::query().first().await?.expect("role").id;
    let link = open_link(&app, &mail, &acme, request_id, "jane@example.com").await?;
    submit(&app, &link, None, &[]).await.assert_redirect();
    let submission = submission_for(request_id).await?;

    app.patch(format!("/dashboard/requests/{request_id}/representation"))
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .form([("opportunity_ref", "lh-08685")])
        .await
        .assert_redirect();

    app.get(format!(
        "/dashboard/requests/{request_id}/submissions/{}",
        submission.id
    ))
    .acting_as(&owner)
    .with_cookies_from(&unlocked)
    .await
    .assert_inertia()
    .component("dashboard/submissions/Show")
    .equals("representation.status", "missing")
    .equals("representation.required", true)
    .equals("representation.opportunityRef", "LH-08685")
    .equals("representation.duplicate", false);

    app.patch(format!("/dashboard/submissions/{}", submission.id))
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .form([("status", "shortlisted")])
        .await
        .assert_status(409);
    assert_eq!(
        submission_for(request_id).await?.status,
        app::models::SubmissionStatus::Received
    );

    app.get(format!("/dashboard/requests/{request_id}"))
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .equals("role.opportunityRef", "LH-08685");
    Ok(())
}
