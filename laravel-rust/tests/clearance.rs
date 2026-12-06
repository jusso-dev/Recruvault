use std::collections::HashMap;

use app::access::guards::{CandidateContext, UnlockedVault, require_candidate, resolve_org_user};
use app::api::keys::{self as api_keys, Owner};
use app::crypto::keys::{self, NewVault};
use app::crypto::vault::{generate_customer_key, parse_customer_key};
use app::domain::clearance::{self, RecordInput};
use app::domain::requests::{self, NewRequest, Recipient};
use app::domain::responses::{self, Response};
use app::jobs::scheduled;
use app::models::{
    AccessToken, ClearanceSponsorType, ClearanceStatus, Membership, OrgRole, Organisation, User, WalletItem,
};
use laravel::db;
use laravel::mail;
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use laravel::time::civil::{Date, date};
use serde_json::json;

// --- Pure lifecycle rules -----------------------------------------------------------------------

#[test]
fn revalidation_follows_the_agsva_cycle_from_the_latest_vetting() {
    let granted = date(2020, 3, 15);
    assert_eq!(
        clearance::next_revalidation("baseline", Some(granted), None),
        Some(date(2035, 3, 15))
    );
    assert_eq!(
        clearance::next_revalidation("nv1", Some(granted), None),
        Some(date(2030, 3, 15))
    );
    assert_eq!(
        clearance::next_revalidation("nv2", Some(granted), None),
        Some(date(2027, 3, 15))
    );
    assert_eq!(
        clearance::next_revalidation("pv", Some(granted), None),
        Some(date(2027, 3, 15))
    );
    assert_eq!(
        clearance::next_revalidation("tspa", Some(granted), None),
        Some(date(2027, 3, 15))
    );

    // A revalidation restarts the cycle; a leap day lands on the last day of February...
    assert_eq!(
        clearance::next_revalidation("nv1", Some(granted), Some(date(2024, 2, 29))),
        Some(date(2034, 2, 28))
    );
    assert_eq!(clearance::next_revalidation("nv1", None, None), None);
    assert_eq!(clearance::normalise_level("TS-PA"), Some("tspa"));
    assert_eq!(clearance::normalise_level("NV1"), Some("nv1"));
    assert_eq!(clearance::normalise_level("secret"), None);
}

#[test]
fn reminders_pick_the_nearest_threshold_reached() {
    let next = date(2027, 12, 10);
    assert_eq!(clearance::due_reminder(next, date(2026, 12, 9)), None);
    assert_eq!(clearance::due_reminder(next, date(2026, 12, 10)), Some(12));
    assert_eq!(clearance::due_reminder(next, date(2027, 6, 9)), Some(12));
    assert_eq!(clearance::due_reminder(next, date(2027, 6, 10)), Some(6));
    assert_eq!(clearance::due_reminder(next, date(2027, 9, 10)), Some(3));
    assert_eq!(clearance::due_reminder(next, date(2027, 11, 10)), Some(1));
    assert_eq!(clearance::due_reminder(next, date(2027, 12, 9)), Some(1));
    assert_eq!(clearance::due_reminder(next, date(2027, 12, 10)), None);
}

#[test]
fn sponsorability_follows_the_disp_caps() {
    let cases = [
        ("baseline", "disp_1", true),
        ("nv1", "disp_1", false),
        ("nv1", "disp_2", true),
        ("nv2", "disp_2", false),
        ("nv2", "disp_3", true),
        ("baseline", "disp_3", true),
        ("pv", "disp_3", false),
        ("tspa", "disp_3", false),
        ("tspa", "commonwealth", true),
        ("nv2", "commonwealth", true),
        ("baseline", "none", false),
    ];
    for (required, sponsor, expected) in cases {
        assert_eq!(
            clearance::can_sponsor(required, sponsor),
            expected,
            "{required} via {sponsor}"
        );
    }

    let monday = date(2026, 12, 7);
    let nv1 = clearance::sponsorability("nv1", "disp_2", monday).expect("nv1");
    assert!(nv1.sponsorable);
    assert_eq!(nv1.median_business_days, Some(70));
    assert_eq!(nv1.fee_cents, Some(172_455));
    // 70 business days from a Monday is exactly 14 weeks...
    assert_eq!(nv1.estimated_clear_by, Some(date(2027, 3, 15)));
    assert_eq!(
        nv1.security_officer_note.as_deref(),
        Some("The DISP member's Security Officer must hold at least NV1.")
    );
    let nv2 = clearance::sponsorability("nv2", "disp_3", monday).expect("nv2");
    assert!(nv2.security_officer_note.expect("note").contains("at least NV2"));

    let pv = clearance::sponsorability("pv", "disp_3", monday).expect("pv");
    assert!(!pv.sponsorable);
    assert!(pv.summary.contains("can't sponsor PV"));
    assert_eq!(pv.estimated_clear_by, None);
    assert_eq!(clearance::add_business_days(date(2026, 12, 11), 1), date(2026, 12, 14));
}

#[test]
fn a_declared_clearance_is_assessed_against_the_requirement() {
    use ClearanceStatus::*;
    assert_eq!(clearance::assess("nv1", Some("nv2"), Some(Active)), "meets");
    assert_eq!(clearance::assess("nv1", Some("nv1"), None), "meets");
    assert_eq!(clearance::assess("nv2", Some("nv1"), Some(Active)), "below");
    assert_eq!(clearance::assess("nv1", Some("nv2"), Some(Inactive)), "inactive");
    assert_eq!(clearance::assess("nv1", Some("nv2"), Some(Expired)), "expired");
    assert_eq!(clearance::assess("nv1", None, None), "not_declared");
}

// --- Fixtures ---------------------------------------------------------------------------------

async fn seeker(email: &str) -> laravel::Result<(User, CandidateContext, UnlockedVault)> {
    let user = create!(User::factory() { email: email }).await?;
    let ctx = require_candidate(Some(&user)).await?;
    let crk = app::crypto::vault::random_bytes::<32>().to_vec();
    let vault = keys::insert_vault_key(NewVault::active("candidate", ctx.candidate_account_id, &crk)).await?;
    Ok((
        user,
        ctx,
        UnlockedVault {
            crk,
            vault_key_id: vault.id,
            vault_version: vault.version,
        },
    ))
}

fn record(level: &str, status: ClearanceStatus, next: Option<Date>) -> RecordInput {
    RecordInput {
        level: level.into(),
        status,
        sponsor_type: ClearanceSponsorType::Disp,
        sponsor_name: Some("Acme Defence".into()),
        granted_on: Some(date(2018, 5, 1)),
        last_revalidated_on: None,
        next_revalidation_on: next,
        csid: Some("CSID-778899".into()),
        changing_employer: false,
        reminders_enabled: true,
    }
}

struct Org {
    org: Organisation,
    key: String,
}

async fn org(slug: &str) -> laravel::Result<Org> {
    let org = create!(Organisation { name: slug, slug: slug }).await?;
    let key = generate_customer_key();
    let crk = parse_customer_key(&key).expect("key");
    keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;
    Ok(Org { org, key })
}

async fn member(org: &Org, email: &str, role: OrgRole) -> laravel::Result<User> {
    let user = create!(User::factory().org() { email: email }).await?;
    let (org_id, user_id) = (org.org.id, user.id.clone());
    create!(Membership {
        org_id,
        user_id: &user_id,
        role
    })
    .await?;
    Ok(user)
}

async fn unlocked(app: &Application, user: &User, org: &Org) -> laravel::testing::TestResponse {
    let response = app
        .post("/vault/unlock")
        .acting_as(user)
        .json(json!({ "encryptionKey": org.key }))
        .await;
    response.assert_redirect();
    response
}

/// A role needing NV1 and a candidate's submission sharing their wallet clearance level.
async fn submitted(owner: &User, seeker_email: &str, ctx: &CandidateContext) -> laravel::Result<(Uuid, Uuid)> {
    let org_ctx = resolve_org_user(Some(owner), None).await.expect("org context");
    let request_id = requests::create(
        &org_ctx,
        NewRequest {
            title: "Cleared analyst".into(),
            field_keys: vec!["clearance_level".into()],
            include_defaults: Some(false),
            ..Default::default()
        },
    )
    .await?;
    clearance::set_requirement(&org_ctx, request_id, Some("nv1"), "disp_2").await?;
    requests::send(&org_ctx, request_id, Recipient::Email(seeker_email.into()), None).await?;
    let token = AccessToken::query()
        .filter(AccessToken::request_id.eq(request_id))
        .first()
        .await?
        .expect("token");
    let field_id: Uuid = db::query!("SELECT id FROM request_fields WHERE request_id = {request_id}")
        .scalar()
        .await?
        .expect("field");
    let item = WalletItem::query()
        .filter(WalletItem::candidate_account_id.eq(ctx.candidate_account_id) & WalletItem::kind.eq("clearance_level"))
        .first()
        .await?
        .expect("level item");

    let submission_id = responses::submit(
        &token,
        Some(ctx.candidate_account_id),
        Response {
            answers: HashMap::from([(field_id, "nv2".to_owned())]),
            files: HashMap::new(),
            consent: true,
            nda: false,
            nda_document_id: None,
            wallet_items_used: vec![item.id],
            representation: None,
        },
    )
    .await?;
    Ok((request_id, submission_id))
}

// --- The candidate's record -------------------------------------------------------------------

#[laravel::test]
async fn a_seeker_keeps_an_encrypted_clearance_record_with_lapse_guidance(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { email: "cleared@example.com" }).await?;
    let key = generate_customer_key();
    let enrolled = app
        .post("/vault/enroll")
        .acting_as(&user)
        .json(json!({ "keyBackupAck": "yes", "keyMode": "import", "encryptionKey": key, "encryptionKeyConfirm": key }))
        .await;
    enrolled.assert_redirect();

    let next = clearance::today()
        .checked_add(laravel::time::ToSpan::months(4))
        .expect("date");
    app.put("/wallet/clearance")
        .acting_as(&user)
        .with_cookies_from(&enrolled)
        .form([
            ("level", "pv"),
            ("status", "inactive"),
            ("sponsor_type", "disp"),
            ("sponsor_name", "Secret Sponsor Pty Ltd"),
            ("granted_on", "2019-04-01"),
            ("next_revalidation_on", &next.to_string()),
            ("csid", "CSID-123456"),
            ("reminders_enabled", "on"),
        ])
        .await
        .assert_redirect();

    app.get("/wallet")
        .acting_as(&user)
        .with_cookies_from(&enrolled)
        .await
        .assert_inertia()
        .component("seeker/Wallet")
        .equals("clearance.level", "pv")
        .equals("clearance.status", "inactive")
        .equals("clearance.sponsorName", "Secret Sponsor Pty Ltd")
        .equals("clearance.csid", "CSID-123456")
        .equals("clearance.selfDeclared", true)
        .equals("clearance.computedNextRevalidationOn", "2026-04-01")
        .equals("clearance.nextRevalidationOn", next.to_string())
        .equals("clearance.guidance.showHandover", true)
        .equals("clearance.guidance.pvTransition", true)
        .has("clearance.guidance.lapseWarning.daysLeft")
        .equals("items.0.type", "clearance_level");

    // The sponsor name and CSID are only ever stored encrypted...
    let stored: String = db::query!("SELECT details_encrypted FROM clearance_records")
        .scalar()
        .await?
        .expect("row");
    assert!(!stored.contains("Secret Sponsor"));
    let leaked: i64 = db::query!("SELECT count(*) FROM wallet_items WHERE value_encrypted LIKE '%CSID%'")
        .scalar()
        .await?
        .unwrap_or(0);
    assert_eq!(leaked, 0);
    assert_eq!(
        db::query!("SELECT count(*) FROM audit_events WHERE action = 'clearance.created'")
            .scalar::<i64>()
            .await?,
        Some(1)
    );

    app.put("/wallet/clearance")
        .acting_as(&user)
        .with_cookies_from(&enrolled)
        .form([("level", "secret"), ("status", "active"), ("sponsor_type", "disp")])
        .await
        .assert_status(422);
    Ok(())
}

// --- Reminders -------------------------------------------------------------------------------

#[laravel::test]
async fn reminders_go_once_per_threshold_while_inactive(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let (_, ctx, vault) = seeker("lapsing@example.com").await?;
    let next = clearance::today()
        .checked_add(laravel::time::ToSpan::months(5))
        .expect("date");
    clearance::save(&ctx, &vault, record("nv1", ClearanceStatus::Inactive, Some(next))).await?;

    let (_, active, active_vault) = seeker("active@example.com").await?;
    clearance::save(
        &active,
        &active_vault,
        record("nv1", ClearanceStatus::Active, Some(next)),
    )
    .await?;
    let (_, opted_out, opted_out_vault) = seeker("quiet@example.com").await?;
    let mut quiet = record("nv1", ClearanceStatus::Inactive, Some(next));
    quiet.reminders_enabled = false;
    clearance::save(&opted_out, &opted_out_vault, quiet).await?;

    assert_eq!(scheduled::queue_clearance_reminders().await?, 1);
    mail.assert_sent_times::<app::mail::Email>(1);
    mail.assert_sent_where::<app::mail::Email>(|sent| {
        sent.has_to("lapsing@example.com") && sent.mailable().body.contains("$1,724.55")
    });

    // A second run, and a direct retry of the same threshold, send nothing...
    assert_eq!(scheduled::queue_clearance_reminders().await?, 0);
    assert!(!clearance::send_reminder(ctx.candidate_account_id, next, 6).await?);
    mail.assert_sent_times::<app::mail::Email>(1);

    app.travel(laravel::time::ToSpan::months(3));
    assert_eq!(scheduled::queue_clearance_reminders().await?, 1);
    assert_eq!(scheduled::queue_clearance_reminders().await?, 0);
    mail.assert_sent_times::<app::mail::Email>(2);

    let thresholds: Vec<i32> = db::query!(
        "SELECT threshold_months FROM clearance_reminders WHERE candidate_account_id = {ctx.candidate_account_id} ORDER BY threshold_months DESC"
    )
    .select()
    .await?
    .iter()
    .map(|r| r.try_get("threshold_months"))
    .collect::<laravel::Result<_>>()?;
    assert_eq!(thresholds, vec![6, 3]);
    Ok(())
}

// --- Attestation and the recruiter side --------------------------------------------------------

#[laravel::test]
async fn only_owners_admins_and_compliance_can_attest(app: Application) -> laravel::Result<()> {
    let _mail = mail::fake();
    let acme = org("acme-clear").await?;
    let owner = member(&acme, "owner@acme.test", OrgRole::Owner).await?;
    let reviewer = member(&acme, "reviewer@acme.test", OrgRole::Reviewer).await?;
    let recruiter = member(&acme, "recruiter@acme.test", OrgRole::Recruiter).await?;
    let compliance = member(&acme, "compliance@acme.test", OrgRole::Compliance).await?;

    let (_, ctx, vault) = seeker("cand@example.com").await?;
    clearance::save(&ctx, &vault, record("nv2", ClearanceStatus::Inactive, None)).await?;
    let (request_id, submission_id) = submitted(&owner, "cand@example.com", &ctx).await?;
    // The reviewer can see the submission once shared, but still can't attest...
    let owner_ctx = resolve_org_user(Some(&owner), None).await.expect("ctx");
    requests::share_submission(&owner_ctx, submission_id, &reviewer.id).await?;

    let attest = |user: &User, cookies: &laravel::testing::TestResponse| {
        app.post(format!("/dashboard/submissions/{submission_id}/clearance-attestation"))
            .acting_as(user)
            .with_cookies_from(cookies)
            .form([
                ("officer_name", "Pat Officer"),
                ("confirmed_on", "2026-12-01"),
                ("note", "Called the CSO"),
            ])
    };
    for denied in [&reviewer, &recruiter] {
        let session = unlocked(&app, denied, &acme).await;
        attest(denied, &session).await.assert_status(403);
    }
    assert_eq!(
        db::query!("SELECT count(*) FROM clearance_attestations")
            .scalar::<i64>()
            .await?,
        Some(0)
    );

    let session = unlocked(&app, &compliance, &acme).await;
    attest(&compliance, &session).await.assert_redirect();
    app.get(format!("/dashboard/requests/{request_id}/submissions/{submission_id}"))
        .acting_as(&compliance)
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .equals("clearance.level", "nv2")
        .equals("clearance.status", "inactive")
        .equals("clearance.required", "nv1")
        .equals("clearance.assessment", "inactive")
        .equals("clearance.selfDeclared", true)
        .equals("clearance.attestation.orgName", "acme-clear")
        .equals("clearance.attestation.confirmedOn", "2026-12-01")
        .equals("clearance.attestation.officerName", "Pat Officer")
        .equals("canAttest", true);

    let stored: String = db::query!("SELECT details_encrypted FROM clearance_attestations")
        .scalar()
        .await?
        .expect("attestation");
    assert!(!stored.contains("Pat Officer"));
    assert_eq!(
        db::query!("SELECT count(*) FROM audit_events WHERE action = 'clearance.attested'")
            .scalar::<i64>()
            .await?,
        Some(1)
    );

    // Purging the submission shreds the snapshot and the attestation with it...
    app::domain::retention::purge_submission(submission_id, app::models::ActorType::System, None).await?;
    assert_eq!(
        db::query!("SELECT count(*) FROM clearance_attestations")
            .scalar::<i64>()
            .await?,
        Some(0)
    );
    assert_eq!(
        db::query!("SELECT count(*) FROM submission_clearances")
            .scalar::<i64>()
            .await?,
        Some(0)
    );
    Ok(())
}

#[laravel::test]
async fn other_tenants_cannot_reach_clearance_data(app: Application) -> laravel::Result<()> {
    let _mail = mail::fake();
    let acme = org("acme-iso").await?;
    let owner = member(&acme, "owner@acme-iso.test", OrgRole::Owner).await?;
    let globex = org("globex-iso").await?;
    let intruder = member(&globex, "owner@globex-iso.test", OrgRole::Owner).await?;

    let (_, ctx, vault) = seeker("iso@example.com").await?;
    clearance::save(&ctx, &vault, record("nv1", ClearanceStatus::Active, None)).await?;
    let (request_id, submission_id) = submitted(&owner, "iso@example.com", &ctx).await?;

    let session = unlocked(&app, &intruder, &globex).await;
    app.post(format!("/dashboard/submissions/{submission_id}/clearance-attestation"))
        .acting_as(&intruder)
        .with_cookies_from(&session)
        .form([("officer_name", "Mallory"), ("confirmed_on", "2026-12-01")])
        .await
        .assert_status(404);
    app.put(format!("/dashboard/requests/{request_id}/clearance"))
        .acting_as(&intruder)
        .with_cookies_from(&session)
        .form([("clearance_required", "baseline"), ("clearance_sponsor", "none")])
        .await
        .assert_status(404);

    let crk = parse_customer_key(&globex.key).expect("key");
    let vault_id: Uuid = db::query!("SELECT id FROM vault_keys WHERE owner_id = {globex.org.id}")
        .scalar()
        .await?
        .expect("vault");
    let scopes = vec!["roles:read".to_string()];
    let issued = api_keys::issue(
        Owner::Organisation,
        globex.org.id,
        &intruder.id,
        "agent",
        &scopes,
        30,
        &crk,
        vault_id,
        None,
    )
    .await?;
    app.get(format!("/api/v1/requests/{request_id}/clearance"))
        .token(&issued.key)
        .await
        .assert_status(404);

    let role: Option<String> = db::query!("SELECT clearance_required FROM requests WHERE id = {request_id}")
        .scalar()
        .await?;
    assert_eq!(role.as_deref(), Some("nv1"));
    Ok(())
}

#[laravel::test]
async fn a_recruiter_sets_a_requirement_and_sees_sponsorability(app: Application) -> laravel::Result<()> {
    let acme = org("acme-role").await?;
    let owner = member(&acme, "owner@acme-role.test", OrgRole::Owner).await?;
    let ctx = resolve_org_user(Some(&owner), None).await.expect("ctx");
    let request_id = requests::create(
        &ctx,
        NewRequest {
            title: "Platform engineer".into(),
            ..Default::default()
        },
    )
    .await?;

    let session = unlocked(&app, &owner, &acme).await;
    app.put(format!("/dashboard/requests/{request_id}/clearance"))
        .acting_as(&owner)
        .with_cookies_from(&session)
        .form([("clearance_required", "nv2"), ("clearance_sponsor", "disp_2")])
        .await
        .assert_redirect();
    app.get(format!("/dashboard/requests/{request_id}"))
        .acting_as(&owner)
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .equals("clearance.required", "nv2")
        .equals("clearance.sponsor", "disp_2")
        .equals("clearance.sponsorability.sponsorable", false);

    let crk = parse_customer_key(&acme.key).expect("key");
    let vault_id: Uuid = db::query!("SELECT id FROM vault_keys WHERE owner_id = {acme.org.id}")
        .scalar()
        .await?
        .expect("vault");
    let scopes = vec!["roles:read".to_string(), "roles:write".to_string()];
    let issued = api_keys::issue(
        Owner::Organisation,
        acme.org.id,
        &owner.id,
        "agent",
        &scopes,
        30,
        &crk,
        vault_id,
        None,
    )
    .await?;
    let response = app
        .put(format!("/api/v1/requests/{request_id}/clearance"))
        .token(&issued.key)
        .json(json!({ "required": "NV2", "sponsor": "disp_3" }))
        .await;
    response.assert_ok();
    assert_eq!(response.json()["clearance"]["sponsorability"]["sponsorable"], true);
    assert_eq!(
        response.json()["clearance"]["sponsorability"]["medianBusinessDays"],
        104
    );
    app.put(format!("/api/v1/requests/{request_id}/clearance"))
        .token(&issued.key)
        .json(json!({ "required": "nv2", "sponsor": "disp_9" }))
        .await
        .assert_status(422);

    let spec = app.get("/api/v1/openapi.json").await;
    assert!(spec.json()["paths"]["/requests/{id}/clearance"]["put"].is_object());
    assert!(spec.json()["paths"]["/me/clearance"]["get"].is_object());
    Ok(())
}

#[laravel::test]
async fn a_seeker_key_reads_and_writes_only_their_clearance(app: Application) -> laravel::Result<()> {
    let (user, ctx, vault) = seeker("api-seeker@example.com").await?;
    let scopes = vec!["profile:read".to_string(), "profile:write".to_string()];
    let issued = api_keys::issue(
        Owner::Candidate,
        ctx.candidate_account_id,
        &user.id,
        "agent",
        &scopes,
        30,
        &vault.crk,
        vault.vault_key_id,
        None,
    )
    .await?;

    let empty = app.get("/api/v1/me/clearance").token(&issued.key).await;
    empty.assert_ok();
    assert!(empty.json()["clearance"].is_null());

    let saved = app
        .put("/api/v1/me/clearance")
        .token(&issued.key)
        .json(json!({
            "level": "nv1", "status": "active", "sponsorType": "commonwealth",
            "grantedOn": "2020-01-15", "csid": "CS-1"
        }))
        .await;
    saved.assert_ok();
    assert_eq!(saved.json()["clearance"]["nextRevalidationOn"], "2030-01-15");
    assert_eq!(saved.json()["clearance"]["remindersEnabled"], true);
    assert_eq!(saved.json()["clearance"]["csid"], "CS-1");
    assert_eq!(saved.json()["clearance"]["selfDeclared"], true);

    app.put("/api/v1/me/clearance")
        .token(&issued.key)
        .json(json!({ "level": "nv1", "status": "dormant", "sponsorType": "commonwealth" }))
        .await
        .assert_status(400);

    let (_, other, _) = seeker("someone-else@example.com").await?;
    assert!(
        app::models::ClearanceRecord::find(other.candidate_account_id)
            .await?
            .is_none()
    );
    Ok(())
}
