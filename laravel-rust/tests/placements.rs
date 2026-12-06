use app::access::guards::{OrgContext, require_candidate, resolve_org_user};
use app::api::keys::{self as api_keys, Owner};
use app::crypto::keys::{self, NewVault};
use app::domain::placements::{self, due_reminder, fee_cents, licence_required, margin};
use app::domain::requests::{self, NewRequest};
use app::jobs::placements::{queue_licence_reminders, run_margin_steps};
use app::mail::Email;
use app::models::{
    AuState, EngagementType, MarginStepStatus, Membership, OrgRole, Organisation, Placement, PlacementMarginStep, User,
};
use laravel::db;
use laravel::mail;
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::civil::Date;
use laravel::time::{Dates, ToSpan};
use serde_json::json;

struct Org {
    id: Uuid,
    key: String,
    crk: Vec<u8>,
    vault_id: Uuid,
    owner: User,
}

async fn organisation(slug: &str) -> laravel::Result<Org> {
    let owner = create!(User::factory().org() { email: format!("owner@{slug}.test") }).await?;
    let org = create!(Organisation { name: slug, slug: slug }).await?;
    member(org.id, &owner, OrgRole::Owner).await?;
    let key = app::crypto::vault::generate_customer_key();
    let crk = app::crypto::vault::parse_customer_key(&key).expect("key").to_vec();
    let vault = keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;
    Ok(Org {
        id: org.id,
        key,
        crk,
        vault_id: vault.id,
        owner,
    })
}

async fn member(org_id: Uuid, user: &User, role: OrgRole) -> laravel::Result<()> {
    let user_id = user.id.clone();
    create!(Membership {
        org_id,
        user_id: &user_id,
        role
    })
    .await?;
    Ok(())
}

async fn org_user(org: &Org, email: &str, role: OrgRole) -> laravel::Result<User> {
    let user = create!(User::factory().org() { email: email }).await?;
    member(org.id, &user, role).await?;
    Ok(user)
}

async fn ctx(user: &User) -> OrgContext {
    resolve_org_user(Some(user), None).await.expect("org context")
}

async fn api_key(org: &Org, user: &User, scopes: &[&str]) -> laravel::Result<String> {
    let scopes: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
    let issued = api_keys::issue(
        Owner::Organisation,
        org.id,
        &user.id,
        "agent",
        &scopes,
        30,
        &org.crk,
        org.vault_id,
        None,
    )
    .await?;
    Ok(issued.key)
}

async fn unlock(app: &Application, user: &User, key: &str) -> TestResponse {
    let unlocked = app
        .post("/vault/unlock")
        .acting_as(user)
        .json(json!({ "encryptionKey": key }))
        .await;
    unlocked.assert_redirect();
    unlocked
}

/// A recruiter's role with one application from `candidate`, moved to "placed".
async fn placed(recruiter: &User, candidate: Option<Uuid>) -> laravel::Result<Placement> {
    let ctx = ctx(recruiter).await;
    let request_id = requests::create(
        &ctx,
        NewRequest {
            title: "Cleared analyst".into(),
            field_keys: vec!["clearance_id".into()],
            include_defaults: Some(false),
            ..Default::default()
        },
    )
    .await?;
    let submission_id: Uuid = db::query!(
        "INSERT INTO submissions (request_id, candidate_account_id, responder_email, status, submitted_at)
         VALUES ({request_id}, {candidate}, 'jane@example.com', 'received', now()) RETURNING id"
    )
    .scalar()
    .await?
    .expect("submission");
    requests::set_submission_status(&ctx, submission_id, "placed", false).await?;
    requests::set_submission_status(&ctx, submission_id, "follow_up", false).await?;
    requests::set_submission_status(&ctx, submission_id, "placed", false).await?;

    let placement = Placement::query()
        .filter(Placement::submission_id.eq(submission_id))
        .first()
        .await?
        .expect("placement opened when placed");
    Ok(placement)
}

fn contract(state: &str, end: Date) -> serde_json::Value {
    json!({
        "engagementType": "contractor_own_company", "startDate": placements::today(), "endDate": end,
        "workState": state, "rateUnit": "hour", "payRateCents": 8_500, "chargeRateCents": 10_000,
        "sjspApplies": "no",
    })
}

async fn audit_count(action: &str) -> laravel::Result<i64> {
    Ok(db::query!("SELECT count(*) FROM audit_events WHERE action = {action}")
        .scalar::<i64>()
        .await?
        .unwrap_or(0))
}

#[laravel::test]
async fn margins_and_fees_are_whole_cents(_app: Application) {
    let m = margin(8_500, 10_000).expect("margin");
    assert_eq!((m.cents, m.basis_points), (1_500, 1_500));
    // $1,000/day charged at $1,234.56: 19.0% exactly rounds half up from 1899.8…
    let m = margin(100_000, 123_456).expect("margin");
    assert_eq!((m.cents, m.basis_points), (23_456, 1_900));
    let m = margin(1, 3).expect("margin");
    assert_eq!((m.cents, m.basis_points), (2, 6_667));
    assert!(margin(100, 0).is_none());
    assert_eq!(fee_cents(12_000_000, 1_800), 2_160_000);
    assert_eq!(fee_cents(9_999_999, 1_750), 1_750_000);
}

#[laravel::test]
async fn licences_are_required_only_where_a_state_scheme_reaches_the_engagement(_app: Application) {
    let licensing = [AuState::Vic, AuState::Qld, AuState::Sa, AuState::Act];
    for state in AuState::ALL {
        for engagement in [
            EngagementType::PaygLabourHire,
            EngagementType::ContractorOwnCompany,
            EngagementType::ContractorUmbrella,
        ] {
            assert_eq!(
                licence_required(state, engagement),
                licensing.contains(&state),
                "{state:?} {engagement:?}"
            );
        }
        assert!(!licence_required(state, EngagementType::Permanent));
    }

    assert_eq!(due_reminder(61, None), None);
    assert_eq!(due_reminder(60, None), Some(60));
    assert_eq!(due_reminder(45, Some(60)), None);
    assert_eq!(due_reminder(30, Some(60)), Some(30));
    assert_eq!(due_reminder(5, None), Some(7));
    assert_eq!(due_reminder(5, Some(7)), None);
    assert_eq!(due_reminder(-1, None), None);
}

#[laravel::test]
async fn placing_an_application_opens_one_record_and_licensing_states_need_a_licence(
    app: Application,
) -> laravel::Result<()> {
    let acme = organisation("acme").await?;
    let placement = placed(&acme.owner, None).await?;
    assert_eq!(Placement::query().count().await?, 1);
    assert_eq!(audit_count("placement.created").await?, 1);
    let key = api_key(&acme, &acme.owner, &["placements:read", "placements:write"]).await?;
    let end = placements::today().plus(180.days());

    app.patch(format!("/api/v1/placements/{}", placement.id))
        .token(&key)
        .json(contract("vic", end))
        .await
        .assert_status(400)
        .assert_json_path(
            "error",
            "VIC requires a labour hire licence. Add the licence number, or add it to the licence register.",
        );

    placements::save_licence(&ctx(&acme.owner).await, AuState::Vic, "LH-VIC-001", end).await?;
    let saved = app
        .patch(format!("/api/v1/placements/{}", placement.id))
        .token(&key)
        .json(contract("vic", end))
        .await;
    saved.assert_ok();
    let body = saved.json();
    assert_eq!(body["placement"]["labourHireLicence"], "LH-VIC-001");
    assert_eq!(body["placement"]["margin"]["cents"], 1_500);
    assert_eq!(body["placement"]["margin"]["basisPoints"], 1_500);

    // NSW has no scheme, so a contractor there needs no licence.
    app.patch(format!("/api/v1/placements/{}", placement.id))
        .token(&key)
        .json(contract("nsw", end))
        .await
        .assert_ok();

    let perm = app
        .patch(format!("/api/v1/placements/{}", placement.id))
        .token(&key)
        .json(json!({
            "engagementType": "permanent", "startDate": placements::today(), "workState": "qld",
            "salaryCents": 12_000_000, "feeBasisPoints": 1_800, "payRateCents": 1,
        }))
        .await;
    perm.assert_ok();
    let perm = perm.json();
    assert_eq!(perm["placement"]["feeCents"], 2_160_000);
    assert_eq!(perm["placement"]["payRateCents"], serde_json::Value::Null);
    assert_eq!(perm["placement"]["endDate"], serde_json::Value::Null);
    Ok(())
}

#[laravel::test]
async fn margin_step_reminders_fire_once_each_then_the_step_goes_overdue(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = organisation("steps").await?;
    let recruiter = org_user(&acme, "recruiter@steps.test", OrgRole::Recruiter).await?;
    let placement = placed(&recruiter, None).await?;
    let recruiter_ctx = ctx(&recruiter).await;
    let end = placements::today().plus(200.days());
    let input = serde_json::from_value(contract("nsw", end))?;
    placements::update(&recruiter_ctx, placement.id, input).await?;

    let effective_on = placements::today().plus(20.days());
    let step = placements::add_step(&recruiter_ctx, placement.id, effective_on, 1_200).await?;

    assert_eq!(run_margin_steps().await?, 0);
    mail.assert_nothing_sent();

    app.travel(7.days());
    assert_eq!(run_margin_steps().await?, 1);
    mail.assert_sent_times::<Email>(1);
    mail.assert_sent_where::<Email>(|sent| {
        sent.has_to("recruiter@steps.test") && sent.subject().starts_with("Margin step-down due on")
    });
    app.travel(1.days());
    run_margin_steps().await?;
    mail.assert_sent_times::<Email>(1);

    app.travel(12.days());
    assert_eq!(run_margin_steps().await?, 1);
    mail.assert_sent_times::<Email>(2);
    mail.assert_sent_where::<Email>(|sent| sent.subject().starts_with("Margin step-down due today"));
    run_margin_steps().await?;
    mail.assert_sent_times::<Email>(2);
    assert_eq!(audit_count("placement.margin_step.reminder_sent").await?, 1);
    assert_eq!(audit_count("placement.margin_step.due_today_sent").await?, 1);

    app.travel(1.days());
    run_margin_steps().await?;
    let step = PlacementMarginStep::find(step.id).await?.expect("step");
    assert_eq!(step.status, MarginStepStatus::Overdue);
    mail.assert_sent_times::<Email>(2);

    let alerts = placements::alerts(&recruiter_ctx).await?;
    assert_eq!(alerts["overdueSteps"][0]["stepId"], json!(step.id));

    placements::confirm_step(&recruiter_ctx, step.id).await?;
    let step = PlacementMarginStep::find(step.id).await?.expect("step");
    assert_eq!(step.status, MarginStepStatus::Applied);
    assert_eq!(placements::alerts(&recruiter_ctx).await?["overdueSteps"], json!([]));
    Ok(())
}

#[laravel::test]
async fn licence_expiry_reminders_go_at_sixty_thirty_and_seven_days(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = organisation("licences").await?;
    org_user(&acme, "admin@licences.test", OrgRole::Admin).await?;
    org_user(&acme, "recruiter@licences.test", OrgRole::Recruiter).await?;
    let expires = placements::today().plus(65.days());
    placements::save_licence(&ctx(&acme.owner).await, AuState::Qld, "LHL-QLD-42", expires).await?;

    assert_eq!(queue_licence_reminders().await?, 0);
    mail.assert_nothing_sent();

    app.travel(5.days());
    queue_licence_reminders().await?;
    mail.assert_sent_times::<Email>(2);
    mail.assert_sent_where::<Email>(|sent| sent.has_to("admin@licences.test"));
    mail.assert_sent_where::<Email>(|sent| sent.has_to("owner@licences.test"));
    queue_licence_reminders().await?;
    mail.assert_sent_times::<Email>(2);

    app.travel(30.days());
    queue_licence_reminders().await?;
    mail.assert_sent_times::<Email>(4);

    app.travel(23.days());
    queue_licence_reminders().await?;
    queue_licence_reminders().await?;
    mail.assert_sent_times::<Email>(6);
    assert_eq!(audit_count("labour_hire_licence.reminder_60d_sent").await?, 1);
    assert_eq!(audit_count("labour_hire_licence.reminder_30d_sent").await?, 1);
    assert_eq!(audit_count("labour_hire_licence.reminder_7d_sent").await?, 1);

    app.travel(10.days());
    queue_licence_reminders().await?;
    mail.assert_sent_times::<Email>(6);
    Ok(())
}

#[laravel::test]
async fn the_dashboard_warns_about_missing_or_expired_licences(app: Application) -> laravel::Result<()> {
    let acme = organisation("warnings").await?;
    let owner_ctx = ctx(&acme.owner).await;
    let placement = placed(&acme.owner, None).await?;
    let licence_expires = placements::today().plus(10.days());
    placements::save_licence(&owner_ctx, AuState::Sa, "SA-LHL-7", licence_expires).await?;
    let input = serde_json::from_value(contract("sa", placements::today().plus(90.days())))?;
    placements::update(&owner_ctx, placement.id, input).await?;
    assert_eq!(placements::alerts(&owner_ctx).await?["licenceWarnings"], json!([]));

    app.travel(11.days());
    let alerts = placements::alerts(&owner_ctx).await?;
    assert_eq!(alerts["licenceWarnings"][0]["problem"], "expired");
    assert_eq!(alerts["licenceWarnings"][0]["state"], "sa");

    let licence = placements::register_entry(acme.id, AuState::Sa)
        .await?
        .expect("licence");
    placements::remove_licence(&owner_ctx, licence.id).await?;
    let unlocked = unlock(&app, &acme.owner, &acme.key).await;
    app.get("/dashboard")
        .acting_as(&acme.owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .component("dashboard/Index")
        .equals("placementAlerts.licenceWarnings.0.problem", "missing");
    Ok(())
}

#[laravel::test]
async fn a_contractor_sees_their_rates_only_after_the_recruiter_shares_them(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = organisation("share").await?;
    let seeker = create!(User::factory() { email: "jane@example.com" }).await?;
    let key = app::crypto::vault::generate_customer_key();
    let enrolled = app
        .post("/vault/enroll")
        .acting_as(&seeker)
        .json(json!({ "keyBackupAck": "yes", "keyMode": "import", "encryptionKey": key, "encryptionKeyConfirm": key }))
        .await;
    enrolled.assert_redirect();
    let candidate = require_candidate(Some(&seeker)).await?;
    let placement = placed(&acme.owner, Some(candidate.candidate_account_id)).await?;
    let owner_ctx = ctx(&acme.owner).await;
    let input = serde_json::from_value(contract("wa", placements::today().plus(120.days())))?;
    placements::update(&owner_ctx, placement.id, input).await?;
    placements::add_step(&owner_ctx, placement.id, placements::today().plus(60.days()), 1_000).await?;
    mail.assert_nothing_sent();

    let seeker_roles = async || app.get("/roles").acting_as(&seeker).with_cookies_from(&enrolled).await;
    seeker_roles()
        .await
        .assert_inertia()
        .component("seeker/Roles")
        .equals("roles.0.rateSummary", serde_json::Value::Null);

    let unlocked = unlock(&app, &acme.owner, &acme.key).await;
    app.post(format!("/dashboard/placements/{}/share", placement.id))
        .acting_as(&acme.owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_redirect();
    mail.assert_sent_where::<Email>(|sent| {
        sent.has_to("jane@example.com")
            && sent.subject().starts_with("Your rate summary")
            && !sent.html().unwrap_or_default().contains("$85")
    });
    assert_eq!(audit_count("placement.shared_with_candidate").await?, 1);

    seeker_roles()
        .await
        .assert_inertia()
        .equals("roles.0.rateSummary.payRateCents", 8_500)
        .equals("roles.0.rateSummary.margin.basisPoints", 1_500)
        .equals("roles.0.rateSummary.upcomingSteps.0.marginBasisPoints", 1_000);

    let mut changed = contract("wa", placements::today().plus(120.days()));
    changed["payRateCents"] = json!(9_000);
    placements::update(&owner_ctx, placement.id, serde_json::from_value(changed)?).await?;
    mail.assert_sent_where::<Email>(|sent| sent.subject().starts_with("Your rate summary changed"));
    mail.assert_sent_times::<Email>(2);
    assert_eq!(audit_count("placement.updated").await?, 2);
    seeker_roles()
        .await
        .assert_inertia()
        .equals("roles.0.rateSummary.margin.cents", 1_000);

    // Sharing is once only.
    app.post(format!("/dashboard/placements/{}/share", placement.id))
        .acting_as(&acme.owner)
        .with_cookies_from(&unlocked)
        .header("X-Inertia", "true")
        .header("Referer", "http://localhost:8000/dashboard/placements")
        .await
        .assert_status(303)
        .assert_session_has("action_error", "The rate summary is already shared.");
    Ok(())
}

#[laravel::test]
async fn roles_decide_who_reads_and_edits_placements(app: Application) -> laravel::Result<()> {
    let acme = organisation("rbac").await?;
    let recruiter = org_user(&acme, "recruiter@rbac.test", OrgRole::Recruiter).await?;
    let other_recruiter = org_user(&acme, "other@rbac.test", OrgRole::Recruiter).await?;
    let reviewer = org_user(&acme, "reviewer@rbac.test", OrgRole::Reviewer).await?;
    let compliance = org_user(&acme, "compliance@rbac.test", OrgRole::Compliance).await?;
    let placement = placed(&recruiter, None).await?;
    let scopes = ["placements:read", "placements:write"];
    let path = format!("/api/v1/placements/{}", placement.id);
    let body = contract("nsw", placements::today().plus(30.days()));

    let recruiter_key = api_key(&acme, &recruiter, &scopes).await?;
    app.patch(&path)
        .token(&recruiter_key)
        .json(body.clone())
        .await
        .assert_ok();
    let listed = app.get("/api/v1/placements").token(&recruiter_key).await;
    assert_eq!(listed.json()["placements"].as_array().map(Vec::len), Some(1));

    let reviewer_key = api_key(&acme, &reviewer, &scopes).await?;
    app.get("/api/v1/placements")
        .token(&reviewer_key)
        .await
        .assert_status(403);
    app.get(&path).token(&reviewer_key).await.assert_status(403);

    let compliance_key = api_key(&acme, &compliance, &scopes).await?;
    let read = app.get(&path).token(&compliance_key).await;
    read.assert_ok();
    assert_eq!(read.json()["placement"]["payRateCents"], 8_500);
    app.patch(&path)
        .token(&compliance_key)
        .json(body.clone())
        .await
        .assert_status(403);
    app.post(format!("{path}/margin-steps"))
        .token(&compliance_key)
        .json(json!({ "effectiveOn": placements::today().plus(10.days()), "marginBasisPoints": 1_000 }))
        .await
        .assert_status(403);

    let other_key = api_key(&acme, &other_recruiter, &scopes).await?;
    app.get(&path).token(&other_key).await.assert_status(404);
    let theirs = app.get("/api/v1/placements").token(&other_key).await;
    assert_eq!(theirs.json()["placements"].as_array().map(Vec::len), Some(0));

    let read_only = api_key(&acme, &recruiter, &["placements:read"]).await?;
    app.patch(&path).token(&read_only).json(body).await.assert_status(403);

    // Compliance opens the page read-only; reviewers don't reach it.
    let unlocked = unlock(&app, &compliance, &acme.key).await;
    app.get(format!("/dashboard/placements/{}", placement.id))
        .acting_as(&compliance)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .component("dashboard/placements/Show")
        .equals("canEdit", false);
    let unlocked = unlock(&app, &reviewer, &acme.key).await;
    app.get("/dashboard/placements")
        .acting_as(&reviewer)
        .with_cookies_from(&unlocked)
        .await
        .assert_status(403);
    Ok(())
}

#[laravel::test]
async fn organisations_never_see_each_others_placements_or_licences(app: Application) -> laravel::Result<()> {
    let acme = organisation("acme-iso").await?;
    let globex = organisation("globex-iso").await?;
    let placement = placed(&acme.owner, None).await?;
    placements::save_licence(
        &ctx(&acme.owner).await,
        AuState::Act,
        "ACT-1",
        placements::today().plus(100.days()),
    )
    .await?;
    let licence = placements::register_entry(acme.id, AuState::Act)
        .await?
        .expect("licence");
    let scopes = ["placements:read", "placements:write"];
    let globex_key = api_key(&globex, &globex.owner, &scopes).await?;

    app.get(format!("/api/v1/placements/{}", placement.id))
        .token(&globex_key)
        .await
        .assert_status(404);
    app.patch(format!("/api/v1/placements/{}", placement.id))
        .token(&globex_key)
        .json(contract("nsw", placements::today().plus(30.days())))
        .await
        .assert_status(404);
    let theirs = app.get("/api/v1/placements").token(&globex_key).await;
    assert_eq!(theirs.json()["placements"].as_array().map(Vec::len), Some(0));

    let globex_ctx = ctx(&globex.owner).await;
    assert!(placements::remove_licence(&globex_ctx, licence.id).await.is_err());
    assert!(placements::register_entry(globex.id, AuState::Act).await?.is_none());
    assert!(placements::register_entry(acme.id, AuState::Act).await?.is_some());
    Ok(())
}

#[laravel::test]
async fn the_compliance_export_is_role_gated_and_audited(app: Application) -> laravel::Result<()> {
    let acme = organisation("export").await?;
    let recruiter = org_user(&acme, "recruiter@export.test", OrgRole::Recruiter).await?;
    let compliance = org_user(&acme, "compliance@export.test", OrgRole::Compliance).await?;
    let owner_ctx = ctx(&acme.owner).await;
    placements::save_licence(
        &owner_ctx,
        AuState::Vic,
        "LH-VIC-9",
        placements::today().plus(300.days()),
    )
    .await?;
    let placement = placed(&recruiter, None).await?;
    let mut input = contract("vic", placements::today().plus(60.days()));
    input["sjspApplies"] = json!("yes");
    input["sjspOrderRef"] = json!("=cmd|' /C calc'!A0");
    placements::update(&ctx(&recruiter).await, placement.id, serde_json::from_value(input)?).await?;

    let unlocked = unlock(&app, &compliance, &acme.key).await;
    let export = app
        .get("/dashboard/placements/export")
        .acting_as(&compliance)
        .with_cookies_from(&unlocked)
        .await;
    export
        .assert_ok()
        .assert_header("content-type", "text/csv; charset=utf-8");
    let csv = export.text();
    let mut lines = csv.lines();
    assert!(lines.next().expect("header").starts_with("\"placement_id\",\"role\""));
    let row = lines.next().expect("row");
    for expected in [
        "\"Contractor via own company\"",
        "\"VIC\"",
        "\"yes\"",
        "\"LH-VIC-9\"",
        "\"$85.00\"",
        "\"$100.00\"",
        "\"15%\"",
        "\"'=cmd|' /C calc'!A0\"",
    ] {
        assert!(row.contains(expected), "{expected} missing from {row}");
    }
    assert_eq!(audit_count("export.placements.csv").await?, 1);

    let unlocked = unlock(&app, &recruiter, &acme.key).await;
    app.get("/dashboard/placements/export")
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .await
        .assert_status(403);
    assert_eq!(audit_count("export.placements.csv").await?, 1);
    Ok(())
}
