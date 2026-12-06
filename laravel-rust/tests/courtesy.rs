use app::access::guards::{OrgContext, UnlockedVault, resolve_org_user};
use app::crypto::keys::{self as crypto_keys, NewVault};
use app::crypto::vault::random_bytes;
use app::domain::courtesy::{self, SettingsInput, business_days, business_days_between};
use app::domain::requests::{set_submission_status, share_submission};
use app::jobs::courtesy::{SendCourtesyMessage, queue_courtesy_messages};
use app::mail::Email;
use app::models::{
    CourtesyKind, CourtesyMessage, CourtesyStatus, JobRequest, Membership, OrgRole, Organisation, Recommendation,
    Submission, SubmissionStatus, User,
};
use laravel::db::{self, Json};
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, civil};
use serde_json::json;

// 2026-12-07 is a Monday. 23:00 UTC is 10:00 the next day in Sydney, so these times are
// mid-morning on the Sydney date one day later.
const MONDAY: &str = "2026-12-06T23:00:00Z";

fn at(s: &str) -> Timestamp {
    s.parse().expect("timestamp")
}

struct Org {
    id: Uuid,
    key: String,
    owner: User,
    crk: Vec<u8>,
    vault: UnlockedVault,
}

async fn org(slug: &str) -> laravel::Result<Org> {
    let owner = create!(User::factory().org() { email: format!("owner@{slug}.test") }).await?;
    let org = create!(Organisation { name: slug, slug: slug }).await?;
    let (org_id, owner_id) = (org.id, owner.id.clone());
    create!(Membership {
        org_id,
        user_id: &owner_id,
        role: OrgRole::Owner
    })
    .await?;
    let key = app::crypto::vault::generate_customer_key();
    let crk = app::crypto::vault::parse_customer_key(&key).expect("key").to_vec();
    let vault = crypto_keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;
    Ok(Org {
        key,
        id: org.id,
        owner,
        vault: UnlockedVault {
            crk: crk.clone(),
            vault_key_id: vault.id,
            vault_version: vault.version,
        },
        crk,
    })
}

async fn member(org: &Org, email: &str, role: OrgRole) -> laravel::Result<User> {
    let user = create!(User::factory().org() { email: email }).await?;
    let (org_id, user_id) = (org.id, user.id.clone());
    create!(Membership {
        org_id,
        user_id: &user_id,
        role
    })
    .await?;
    Ok(user)
}

async fn ctx(user: &User) -> OrgContext {
    resolve_org_user(Some(user), None).await.expect("org context")
}

async fn application(org: &Org, email: &str, submitted: Timestamp) -> laravel::Result<Submission> {
    let (org_id, by) = (org.id, org.owner.id.clone());
    let role = create!(JobRequest {
        org_id,
        created_by: &by,
        title: "Cleared analyst",
        skills: Json(Vec::<String>::new()),
    })
    .await?;
    let request_id = role.id;
    let id: Uuid = db::query!(
        "INSERT INTO submissions (request_id, responder_email, status, submitted_at, created_at, updated_at)
         VALUES ({request_id}, {email}, 'received', {submitted}, {submitted}, {submitted}) RETURNING id"
    )
    .scalar()
    .await?
    .expect("submission");
    Ok(Submission::find(id).await?.expect("submission"))
}

/// Shares record the database clock, so pin them to the test's clock...
async fn share(org: &Org, submission: &Submission, reviewer: &User, when: Timestamp) -> laravel::Result<()> {
    share_submission(&ctx(&org.owner).await, submission.id, &reviewer.id).await?;
    let (id, user) = (submission.id, reviewer.id.clone());
    db::query!("UPDATE submission_shares SET created_at = {when} WHERE submission_id = {id} AND user_id = {user}")
        .update()
        .await?;
    Ok(())
}

async fn messages(submission_id: Uuid, kind: CourtesyKind) -> laravel::Result<Vec<CourtesyMessage>> {
    CourtesyMessage::query()
        .filter(CourtesyMessage::submission_id.eq(submission_id) & CourtesyMessage::kind.eq(kind))
        .get()
        .await
}

async fn run(app: &Application, to: &str) -> laravel::Result<()> {
    app.travel_to(at(to));
    queue_courtesy_messages().await?;
    Ok(())
}

#[test]
fn business_days_skip_weekends() {
    let date = |s: &str| s.parse::<civil::Date>().expect("date");
    assert_eq!(business_days(date("2026-12-07"), date("2026-12-07")), 0);
    assert_eq!(business_days(date("2026-12-07"), date("2026-12-08")), 1);
    assert_eq!(
        business_days(date("2026-12-11"), date("2026-12-14")),
        1,
        "Friday to Monday"
    );
    assert_eq!(
        business_days(date("2026-12-12"), date("2026-12-14")),
        1,
        "Saturday to Monday"
    );
    assert_eq!(
        business_days(date("2026-12-12"), date("2026-12-13")),
        0,
        "within a weekend"
    );
    assert_eq!(business_days(date("2026-12-07"), date("2026-12-21")), 10, "two weeks");
    assert_eq!(business_days(date("2026-12-09"), date("2026-12-24")), 11);
    assert_eq!(business_days(date("2026-12-14"), date("2026-12-07")), 0, "backwards");
    // Friday 3pm UTC is Saturday 2am in Sydney, so nothing has elapsed by Sunday...
    assert_eq!(
        business_days_between(at("2026-12-11T15:00:00Z"), at("2026-12-13T03:00:00Z")),
        0
    );
}

#[test]
fn templates_fill_placeholders_once() {
    let filled = courtesy::render(
        "Hi {first_name}, {role_title} at {org_name}. {unknown} {",
        &[
            ("first_name", "Sam"),
            ("role_title", "{org_name}"),
            ("org_name", "Acme"),
        ],
    );
    assert_eq!(filled, "Hi Sam, {org_name} at Acme. {unknown} {");
    assert!(courtesy::DEFAULT_IN_PROGRESS_TEMPLATE.contains("{first_name}"));
    assert!(courtesy::DEFAULT_NOT_PROGRESSING_TEMPLATE.contains("{role_title}"));
}

#[laravel::test]
async fn a_stalled_application_gets_one_update_per_stall(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-stall").await?;
    let submission = application(&acme, "candidate@example.com", at(MONDAY)).await?;

    run(&app, "2026-12-18T23:00:00Z").await?;
    assert!(
        messages(submission.id, CourtesyKind::InProgress).await?.is_empty(),
        "9 business days"
    );

    run(&app, "2026-12-20T23:00:00Z").await?;
    let sent = messages(submission.id, CourtesyKind::InProgress).await?;
    assert_eq!(sent.len(), 1, "10 business days");
    assert_eq!(sent[0].status, CourtesyStatus::Sent);
    mail.assert_sent_where::<Email>(|m| {
        m.has_to("candidate@example.com")
            && m.subject().contains("Cleared analyst")
            && m.text()
                .is_some_and(|t| t.contains("acme-stall") && t.contains("Hi there"))
    });

    run(&app, "2026-12-21T23:00:00Z").await?;
    run(&app, "2027-01-01T23:00:00Z").await?;
    assert_eq!(
        messages(submission.id, CourtesyKind::InProgress).await?.len(),
        1,
        "same stall"
    );
    mail.assert_sent_times::<Email>(1);

    let actions: Vec<String> = db::query!("SELECT action FROM audit_events WHERE action LIKE 'courtesy.%'")
        .select()
        .await?
        .iter()
        .filter_map(|r| r.try_get("action").ok())
        .collect();
    assert_eq!(actions, vec!["courtesy.in_progress_sent".to_owned()]);
    Ok(())
}

#[laravel::test]
async fn a_new_stall_after_a_stage_change_gets_another_update(app: Application) -> laravel::Result<()> {
    let _mail = laravel::mail::fake();
    let acme = org("acme-restall").await?;
    let submission = application(&acme, "candidate@example.com", at(MONDAY)).await?;
    run(&app, "2026-12-20T23:00:00Z").await?;

    app.travel_to(at("2026-12-22T23:00:00Z"));
    set_submission_status(&ctx(&acme.owner).await, submission.id, "shortlisted", false).await?;
    run(&app, "2027-01-04T23:00:00Z").await?;
    assert_eq!(
        messages(submission.id, CourtesyKind::InProgress).await?.len(),
        1,
        "9 business days"
    );
    run(&app, "2027-01-05T23:00:00Z").await?;
    assert_eq!(messages(submission.id, CourtesyKind::InProgress).await?.len(), 2);
    Ok(())
}

#[laravel::test]
async fn suppressed_addresses_are_skipped_and_logged(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-suppressed").await?;
    let submission = application(&acme, "bounced@example.com", at(MONDAY)).await?;
    db::query!("INSERT INTO suppressions (email, reason) VALUES ('bounced@example.com', 'email.bounced')")
        .insert()
        .await?;

    run(&app, "2026-12-20T23:00:00Z").await?;
    mail.assert_nothing_sent();
    let logged = messages(submission.id, CourtesyKind::InProgress).await?;
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0].status, CourtesyStatus::Suppressed);

    run(&app, "2026-12-27T23:00:00Z").await?;
    assert_eq!(messages(submission.id, CourtesyKind::InProgress).await?.len(), 1);
    Ok(())
}

#[laravel::test]
async fn not_progressing_sends_now_or_after_a_24_hour_hold(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-decline").await?;
    let owner = ctx(&acme.owner).await;
    app.travel_to(at(MONDAY));

    let now = application(&acme, "now@example.com", at(MONDAY)).await?;
    set_submission_status(&owner, now.id, "declined", false).await?;
    mail.assert_sent_where::<Email>(|m| {
        m.has_to("now@example.com") && m.text().is_some_and(|t| t.contains("won't be progressing"))
    });
    set_submission_status(&owner, now.id, "declined", false).await?;
    mail.assert_sent_times::<Email>(1);

    let held = application(&acme, "held@example.com", at(MONDAY)).await?;
    set_submission_status(&owner, held.id, "declined", true).await?;
    mail.assert_sent_times::<Email>(1);
    run(&app, "2026-12-07T22:00:00Z").await?;
    mail.assert_sent_times::<Email>(1);
    run(&app, "2026-12-07T23:00:00Z").await?;
    mail.assert_sent_where::<Email>(|m| m.has_to("held@example.com"));
    mail.assert_sent_times::<Email>(2);

    let undone = application(&acme, "undone@example.com", at(MONDAY)).await?;
    app.travel_to(at(MONDAY));
    set_submission_status(&owner, undone.id, "declined", true).await?;
    set_submission_status(&owner, undone.id, "under_review", false).await?;
    run(&app, "2026-12-08T23:00:00Z").await?;
    mail.assert_sent_times::<Email>(2);
    let logged = messages(undone.id, CourtesyKind::NotProgressing).await?;
    assert_eq!(logged[0].status, CourtesyStatus::Cancelled);

    let audited = |action: &'static str| async move {
        db::query!("SELECT count(*) FROM audit_events WHERE action = {action}")
            .scalar::<i64>()
            .await
            .map(|n| n.unwrap_or(0))
    };
    assert_eq!(audited("courtesy.not_progressing_sent").await?, 2);
    assert_eq!(audited("courtesy.not_progressing_held").await?, 2);
    assert_eq!(audited("courtesy.not_progressing_cancelled").await?, 1);
    Ok(())
}

#[laravel::test]
async fn the_held_decision_is_hidden_from_the_candidate_until_it_sends(app: Application) -> laravel::Result<()> {
    let _mail = laravel::mail::fake();
    let acme = org("acme-hidden").await?;
    let seeker = create!(User::factory() { email: "seeker@example.com", name: "Sam Citizen" }).await?;
    let account = app::access::guards::require_candidate(Some(&seeker)).await?;
    let submission = application(&acme, "seeker@example.com", at(MONDAY)).await?;
    let (id, account_id) = (submission.id, account.candidate_account_id);
    db::query!("UPDATE submissions SET candidate_account_id = {account_id} WHERE id = {id}")
        .update()
        .await?;
    let crk = random_bytes::<32>().to_vec();
    let vault = crypto_keys::insert_vault_key(NewVault::active("candidate", account_id, &crk)).await?;
    let issued = app::api::keys::issue(
        app::api::keys::Owner::Candidate,
        account_id,
        &seeker.id,
        "agent",
        &["applications:read".to_owned()],
        30,
        &crk,
        vault.id,
        None,
    )
    .await?;

    app.travel_to(at(MONDAY));
    set_submission_status(&ctx(&acme.owner).await, id, "declined", true).await?;
    let listed = app.get("/api/v1/me/applications").token(&issued.key).await;
    assert_eq!(listed.json()["applications"][0]["status"], "under_review");

    run(&app, "2026-12-07T23:30:00Z").await?;
    let listed = app.get("/api/v1/me/applications").token(&issued.key).await;
    assert_eq!(listed.json()["applications"][0]["status"], "declined");
    assert_eq!(listed.json()["applications"][0]["statusLabel"], "Not progressing");
    assert!(listed.json()["applications"][0]["lastUpdateAt"].is_string());
    Ok(())
}

#[laravel::test]
async fn reviewers_are_nudged_at_most_three_times(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-nudge").await?;
    let reviewer = member(&acme, "reviewer@acme-nudge.test", OrgRole::Reviewer).await?;
    let submission = application(&acme, "candidate@example.com", at(MONDAY)).await?;
    app.travel_to(at(MONDAY));
    share(&acme, &submission, &reviewer, at(MONDAY)).await?;
    db::query!("INSERT INTO courtesy_settings (org_id, candidate_deadline_days) VALUES ({acme.id}, 60)")
        .insert()
        .await?;

    run(&app, "2026-12-08T23:00:00Z").await?;
    assert!(messages(submission.id, CourtesyKind::ReviewerNudge).await?.is_empty());

    let overview = courtesy::overview(&ctx(&acme.owner).await).await?;
    assert_eq!(overview.waiting.len(), 1);
    assert_eq!(overview.waiting[0].business_days_waiting, 2);
    assert!(!overview.waiting[0].overdue);

    for (day, expected) in [
        ("2026-12-09T23:00:00Z", 1),
        ("2026-12-10T23:00:00Z", 1),
        ("2026-12-14T23:00:00Z", 2),
        ("2026-12-17T23:00:00Z", 3),
        ("2026-12-22T23:00:00Z", 3),
        ("2027-01-20T23:00:00Z", 3),
    ] {
        run(&app, day).await?;
        assert_eq!(
            messages(submission.id, CourtesyKind::ReviewerNudge).await?.len(),
            expected,
            "{day}"
        );
    }
    mail.assert_sent_where::<Email>(|m| {
        m.has_to("reviewer@acme-nudge.test") && m.subject().contains("waiting for your review")
    });
    mail.assert_sent_times::<Email>(3);

    let overview = courtesy::overview(&ctx(&acme.owner).await).await?;
    assert!(overview.waiting[0].overdue);
    assert_eq!(overview.waiting[0].nudges_sent, 3);
    assert_eq!(overview.waiting[0].reviewer_name, reviewer.name);
    Ok(())
}

#[laravel::test]
async fn a_reviewer_response_stops_the_nudges(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-respond").await?;
    let reviewer = member(&acme, "reviewer@acme-respond.test", OrgRole::Reviewer).await?;
    let recruiter = member(&acme, "recruiter@acme-respond.test", OrgRole::Recruiter).await?;
    let submission = application(&acme, "candidate@example.com", at(MONDAY)).await?;
    app.travel_to(at(MONDAY));
    share(&acme, &submission, &reviewer, at(MONDAY)).await?;

    let reviewer_ctx = ctx(&reviewer).await;
    let recruiter_ctx = ctx(&recruiter).await;
    assert!(
        courtesy::record_feedback(
            &recruiter_ctx,
            &acme.vault,
            submission.id,
            Recommendation::Recommend,
            None
        )
        .await
        .is_err(),
        "only the reviewers it was shared with can respond"
    );
    courtesy::record_feedback(
        &reviewer_ctx,
        &acme.vault,
        submission.id,
        Recommendation::DoNotRecommend,
        Some("Clearance level doesn't match."),
    )
    .await?;
    courtesy::record_feedback(
        &reviewer_ctx,
        &acme.vault,
        submission.id,
        Recommendation::Recommend,
        Some("Strong on Azure."),
    )
    .await?;

    let stored: Option<String> =
        db::query!("SELECT note_encrypted FROM reviewer_feedback WHERE submission_id = {submission.id}")
            .scalar()
            .await?;
    assert!(stored.is_some_and(|s| !s.contains("Azure")));
    let feedback = courtesy::feedback_for(&ctx(&acme.owner).await, submission.id, &acme.crk).await?;
    assert_eq!(feedback.len(), 1);
    assert_eq!(feedback[0].recommendation, Recommendation::Recommend);
    assert_eq!(feedback[0].note.as_deref(), Some("Strong on Azure."));

    run(&app, "2026-12-20T23:00:00Z").await?;
    assert!(messages(submission.id, CourtesyKind::ReviewerNudge).await?.is_empty());
    assert!(courtesy::overview(&ctx(&acme.owner).await).await?.waiting.is_empty());
    mail.assert_sent_times::<Email>(1);
    mail.assert_sent_where::<Email>(|m| m.has_to("candidate@example.com"));
    Ok(())
}

#[laravel::test]
async fn existing_organisations_start_off_and_new_ones_on(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let existing = org("acme-existing").await?;
    db::transaction(async |tx| courtesy::keep_off_for_existing_organisations(tx).await).await?;
    let fresh = org("acme-fresh").await?;
    let old_submission = application(&existing, "old@example.com", at(MONDAY)).await?;
    let new_submission = application(&fresh, "new@example.com", at(MONDAY)).await?;

    assert!(!courtesy::settings(existing.id).await?.enabled);
    let defaults = courtesy::settings(fresh.id).await?;
    assert!(defaults.enabled);
    assert_eq!(defaults.candidate_deadline_days, 10);
    assert_eq!(defaults.reviewer_deadline_days, 3);

    run(&app, "2026-12-20T23:00:00Z").await?;
    assert!(messages(old_submission.id, CourtesyKind::InProgress).await?.is_empty());
    assert_eq!(messages(new_submission.id, CourtesyKind::InProgress).await?.len(), 1);
    mail.assert_sent_times::<Email>(1);

    let owed = courtesy::overview(&ctx(&existing.owner).await).await?;
    assert!(!owed.guarantee_enabled);
    assert_eq!(
        owed.owed.len(),
        1,
        "a candidate is still owed a response while the guarantee is off"
    );
    Ok(())
}

#[laravel::test]
async fn only_owners_and_admins_change_the_settings(app: Application) -> laravel::Result<()> {
    let acme = org("acme-rbac").await?;
    let admin = member(&acme, "admin@acme-rbac.test", OrgRole::Admin).await?;
    let recruiter = member(&acme, "recruiter@acme-rbac.test", OrgRole::Recruiter).await?;
    let input = || SettingsInput {
        enabled: false,
        candidate_deadline_days: 5,
        reviewer_deadline_days: 2,
        in_progress_template: Some("Hi {first_name}, still going on {role_title}.".into()),
        not_progressing_template: Some(courtesy::DEFAULT_NOT_PROGRESSING_TEMPLATE.into()),
    };

    assert!(
        courtesy::update_settings(&ctx(&recruiter).await, input())
            .await
            .is_err()
    );
    assert!(courtesy::settings(acme.id).await?.enabled);

    let key = acme.key.clone();
    let unlocked = app
        .post("/vault/unlock")
        .acting_as(&recruiter)
        .json(json!({ "encryptionKey": key }))
        .await;
    app.put("/dashboard/settings/courtesy")
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .json(json!({ "candidate_deadline_days": 5, "reviewer_deadline_days": 2 }))
        .await
        .assert_status(403);
    app.put("/dashboard/settings/courtesy")
        .json(json!({ "candidate_deadline_days": 5, "reviewer_deadline_days": 2 }))
        .await
        .assert_status(401);

    courtesy::update_settings(&ctx(&admin).await, input()).await?;
    let saved = courtesy::settings(acme.id).await?;
    assert!(!saved.enabled);
    assert_eq!(saved.candidate_deadline_days, 5);
    assert_eq!(
        saved.in_progress_template,
        "Hi {first_name}, still going on {role_title}."
    );
    let stored = db::query!("SELECT not_progressing_template FROM courtesy_settings WHERE org_id = {acme.id}")
        .scalar::<Option<String>>()
        .await?;
    assert_eq!(stored, Some(None), "the default wording stays the default");

    let bad = SettingsInput {
        candidate_deadline_days: 0,
        ..input()
    };
    assert!(courtesy::update_settings(&ctx(&admin).await, bad).await.is_err());
    let audited: Option<i64> =
        db::query!("SELECT count(*) FROM audit_events WHERE action = 'courtesy.settings_updated'")
            .scalar()
            .await?;
    assert_eq!(audited, Some(1));
    Ok(())
}

#[laravel::test]
async fn an_owner_saves_settings_through_the_settings_page(app: Application) -> laravel::Result<()> {
    let acme = org("acme-page").await?;
    let key = acme.key.clone();
    let unlocked = app
        .post("/vault/unlock")
        .acting_as(&acme.owner)
        .json(json!({ "encryptionKey": key }))
        .await;
    unlocked.assert_redirect();

    app.put("/dashboard/settings/courtesy")
        .acting_as(&acme.owner)
        .with_cookies_from(&unlocked)
        .form([
            ("enabled", "on"),
            ("candidate_deadline_days", "7"),
            ("reviewer_deadline_days", "2"),
            ("in_progress_template", ""),
        ])
        .await
        .assert_redirect();
    app.put("/dashboard/settings/courtesy")
        .acting_as(&acme.owner)
        .with_cookies_from(&unlocked)
        .form([("candidate_deadline_days", "99"), ("reviewer_deadline_days", "2")])
        .await
        .assert_invalid(&["candidate_deadline_days"]);

    app.get("/dashboard/settings")
        .acting_as(&acme.owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .component("dashboard/Settings")
        .equals("courtesy.enabled", true)
        .equals("courtesy.candidateDeadlineDays", 7);
    app.get("/dashboard")
        .acting_as(&acme.owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .component("dashboard/Index")
        .has("courtesy.owed")
        .has("courtesy.waiting");
    Ok(())
}

#[laravel::test]
async fn a_reviewer_records_a_recommendation_on_the_shared_view(app: Application) -> laravel::Result<()> {
    let acme = org("acme-view").await?;
    let reviewer = member(&acme, "reviewer@acme-view.test", OrgRole::Reviewer).await?;
    let other = member(&acme, "other@acme-view.test", OrgRole::Reviewer).await?;
    let submission = application(&acme, "candidate@example.com", at(MONDAY)).await?;
    share(&acme, &submission, &reviewer, at(MONDAY)).await?;
    let key = acme.key.clone();
    let unlock = async |user: &User| {
        app.post("/vault/unlock")
            .acting_as(user)
            .json(json!({ "encryptionKey": key }))
            .await
    };

    let unlocked = unlock(&reviewer).await;
    app.get(format!(
        "/dashboard/requests/{}/submissions/{}",
        submission.request_id, submission.id
    ))
    .acting_as(&reviewer)
    .with_cookies_from(&unlocked)
    .await
    .assert_inertia()
    .component("dashboard/submissions/Show")
    .equals("canGiveFeedback", true);
    let viewed: Option<bool> =
        db::query!("SELECT first_viewed_at IS NOT NULL FROM submission_shares WHERE submission_id = {submission.id}")
            .scalar()
            .await?;
    assert_eq!(viewed, Some(true), "opening it counts as a response");

    app.post(format!("/dashboard/submissions/{}/feedback", submission.id))
        .acting_as(&reviewer)
        .with_cookies_from(&unlocked)
        .form([("recommendation", "recommend"), ("note", "Good fit.")])
        .await
        .assert_redirect();
    app.post(format!("/dashboard/submissions/{}/feedback", submission.id))
        .acting_as(&reviewer)
        .with_cookies_from(&unlocked)
        .form([("recommendation", "maybe")])
        .await
        .assert_invalid(&["recommendation"]);

    let other_unlocked = unlock(&other).await;
    app.post(format!("/dashboard/submissions/{}/feedback", submission.id))
        .acting_as(&other)
        .with_cookies_from(&other_unlocked)
        .form([("recommendation", "recommend")])
        .await
        .assert_status(404);

    let owner_unlocked = unlock(&acme.owner).await;
    app.get(format!(
        "/dashboard/requests/{}/submissions/{}",
        submission.request_id, submission.id
    ))
    .acting_as(&acme.owner)
    .with_cookies_from(&owner_unlocked)
    .await
    .assert_inertia()
    .equals("feedback.0.recommendation", "recommend")
    .equals("feedback.0.note", "Good fit.")
    .equals("canGiveFeedback", false);
    Ok(())
}

#[laravel::test]
async fn organisations_never_see_each_others_courtesy_data(app: Application) -> laravel::Result<()> {
    let _mail = laravel::mail::fake();
    let acme = org("acme-tenant").await?;
    let globex = org("globex-tenant").await?;
    let globex_reviewer = member(&globex, "reviewer@globex-tenant.test", OrgRole::Reviewer).await?;
    let acme_submission = application(&acme, "a@example.com", at(MONDAY)).await?;
    let globex_submission = application(&globex, "g@example.com", at(MONDAY)).await?;
    app.travel_to(at(MONDAY));
    share(&globex, &globex_submission, &globex_reviewer, at(MONDAY)).await?;
    app.travel_to(at("2026-12-20T23:00:00Z"));

    let acme_view = courtesy::overview(&ctx(&acme.owner).await).await?;
    assert_eq!(acme_view.owed.len(), 1);
    assert_eq!(acme_view.owed[0].submission_id, acme_submission.id);
    assert!(acme_view.waiting.is_empty());
    let globex_view = courtesy::overview(&ctx(&globex.owner).await).await?;
    assert_eq!(globex_view.waiting.len(), 1);

    let acme_ctx = ctx(&acme.owner).await;
    assert!(
        set_submission_status(&acme_ctx, globex_submission.id, "declined", false)
            .await
            .is_err()
    );
    assert!(
        courtesy::record_feedback(
            &acme_ctx,
            &acme.vault,
            globex_submission.id,
            Recommendation::Recommend,
            None
        )
        .await
        .is_err()
    );
    assert!(
        messages(globex_submission.id, CourtesyKind::NotProgressing)
            .await?
            .is_empty()
    );

    courtesy::update_settings(
        &acme_ctx,
        SettingsInput {
            enabled: false,
            candidate_deadline_days: 10,
            reviewer_deadline_days: 3,
            in_progress_template: None,
            not_progressing_template: None,
        },
    )
    .await?;
    assert!(courtesy::settings(globex.id).await?.enabled);
    Ok(())
}

#[laravel::test]
async fn the_recruiter_report_lists_who_is_owed_and_who_is_waiting(app: Application) -> laravel::Result<()> {
    let acme = org("acme-report").await?;
    let reviewer = member(&acme, "reviewer@acme-report.test", OrgRole::Reviewer).await?;
    let submission = application(&acme, "candidate@example.com", at(MONDAY)).await?;
    app.travel_to(at(MONDAY));
    share(&acme, &submission, &reviewer, at(MONDAY)).await?;
    let issued = app::api::keys::issue(
        app::api::keys::Owner::Organisation,
        acme.id,
        &acme.owner.id,
        "agent",
        &["reports:read".to_owned()],
        30,
        &acme.crk,
        acme.vault.vault_key_id,
        None,
    )
    .await?;

    app.travel_to(at("2026-12-20T23:00:00Z"));
    let report = app.get("/api/v1/reports/recruiter").token(&issued.key).await;
    report.assert_ok();
    let body = report.json();
    assert_eq!(body["summary"]["candidatesOwedResponse"], 1);
    assert_eq!(body["summary"]["reviewersOverdue"], 1);
    assert_eq!(body["courtesy"]["candidatesOwedResponse"][0]["businessDaysWaiting"], 10);
    assert_eq!(
        body["courtesy"]["waitingOnReviewers"][0]["reviewerName"],
        reviewer.name.as_str()
    );
    assert_eq!(body["courtesy"]["waitingOnReviewers"][0]["businessDaysWaiting"], 10);
    assert!(body["definitions"]["candidatesOwedResponse"].is_string());
    Ok(())
}

#[laravel::test]
async fn a_queued_message_sends_once(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-once").await?;
    let submission = application(&acme, "candidate@example.com", at(MONDAY)).await?;
    app.travel_to(at(MONDAY));
    set_submission_status(&ctx(&acme.owner).await, submission.id, "declined", true).await?;
    let message = messages(submission.id, CourtesyKind::NotProgressing).await?.remove(0);

    app.job(SendCourtesyMessage { message_id: message.id })
        .await
        .assert_succeeded();
    mail.assert_nothing_sent();

    app.travel_to(at("2026-12-08T00:00:00Z"));
    app.job(SendCourtesyMessage { message_id: message.id })
        .await
        .assert_succeeded();
    app.job(SendCourtesyMessage { message_id: message.id })
        .await
        .assert_succeeded();
    mail.assert_sent_times::<Email>(1);

    let submission = Submission::find(submission.id).await?.expect("submission");
    assert_eq!(submission.status, SubmissionStatus::Declined);
    Ok(())
}
