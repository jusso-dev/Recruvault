use app::access::guards::{CandidateContext, require_candidate, resolve_org_user};
use app::crypto::keys::{self, NewVault};
use app::crypto::vault::{generate_customer_key, parse_customer_key, random_bytes};
use app::domain::requests::{self, NewRequest};
use app::domain::retention;
use app::models::{ActorType, Membership, OrgRole, Organisation, Timesheet, TimesheetApproval, TimesheetSetup, User};
use laravel::db;
use laravel::mail::{self, MailFake};
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::json;

const PERIOD_END: &str = "2026-12-06";

/// Monday 7 December 2026, midday in Sydney: the week ending Sunday 6 December has just ended.
fn monday() -> Timestamp {
    "2026-12-07T01:00:00Z".parse().unwrap()
}

struct Org {
    id: Uuid,
    owner: User,
    unlocked: TestResponse,
}

async fn member(org_id: Uuid, email: &str, role: OrgRole) -> laravel::Result<User> {
    let user = create!(User::factory().org() { email: email }).await?;
    let user_id = user.id.clone();
    create!(Membership {
        org_id,
        user_id: &user_id,
        role
    })
    .await?;
    Ok(user)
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

async fn organisation(app: &Application, slug: &str) -> laravel::Result<(Org, String)> {
    let org = create!(Organisation { name: slug, slug: slug }).await?;
    let owner = member(org.id, &format!("owner@{slug}.test"), OrgRole::Owner).await?;
    let key = generate_customer_key();
    let crk = parse_customer_key(&key).expect("key").to_vec();
    keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;
    let unlocked = unlock(app, &owner, &key).await;
    Ok((
        Org {
            id: org.id,
            owner,
            unlocked,
        },
        key,
    ))
}

struct Contractor {
    user: User,
    ctx: CandidateContext,
    submission_id: Uuid,
}

async fn placed_contractor(org: &Org, created_by: &User, name: &str, email: &str) -> laravel::Result<Contractor> {
    let ctx = resolve_org_user(Some(created_by), None).await.expect("org ctx");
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
    let user = create!(User::factory() { name: name, email: email }).await?;
    let candidate = require_candidate(Some(&user)).await?;
    keys::insert_vault_key(NewVault::active(
        "candidate",
        candidate.candidate_account_id,
        &random_bytes::<32>(),
    ))
    .await?;
    let account = candidate.candidate_account_id;
    let submission_id: Uuid = db::query!(
        "INSERT INTO submissions (request_id, candidate_account_id, status, submitted_at)
         VALUES ({request_id}, {account}, 'placed', now()) RETURNING id"
    )
    .scalar()
    .await?
    .expect("submission");
    let _ = org;
    Ok(Contractor {
        user,
        ctx: candidate,
        submission_id,
    })
}

fn setup_form() -> [(&'static str, &'static str); 6] {
    [
        ("approver_name", "Pat Approver"),
        ("approver_email", "Pat@Client.test"),
        ("period_end_weekday", "7"),
        ("unit", "hours"),
        ("expected_quantity", "38"),
        ("starts_on", "2026-11-30"),
    ]
}

async fn enable(app: &Application, org: &Org, contractor: &Contractor) -> laravel::Result<TimesheetSetup> {
    app.put(format!(
        "/dashboard/submissions/{}/timesheet-setup",
        contractor.submission_id
    ))
    .acting_as(&org.owner)
    .with_cookies_from(&org.unlocked)
    .form(setup_form())
    .await
    .assert_redirect();
    Ok(TimesheetSetup::query()
        .filter(TimesheetSetup::submission_id.eq(contractor.submission_id))
        .first()
        .await?
        .expect("setup"))
}

async fn save(app: &Application, contractor: &Contractor, setup: &TimesheetSetup, hours: &[&str]) {
    let dates = ["2026-11-30", "2026-12-01", "2026-12-02", "2026-12-03", "2026-12-04"];
    let mut form: Vec<(String, String)> = Vec::new();
    for (index, quantity) in hours.iter().enumerate() {
        form.push((format!("days[{index}][date]"), dates[index].to_owned()));
        form.push((format!("days[{index}][quantity]"), (*quantity).to_owned()));
        if index == 0 {
            form.push((format!("days[{index}][note]"), "Site induction".to_owned()));
        }
    }
    app.put(format!("/timesheets/{}/{PERIOD_END}", setup.id))
        .acting_as(&contractor.user)
        .form(form)
        .await
        .assert_redirect();
}

async fn submit(app: &Application, contractor: &Contractor, setup: &TimesheetSetup) -> TestResponse {
    app.post(format!("/timesheets/{}/{PERIOD_END}/submission", setup.id))
        .acting_as(&contractor.user)
        .await
}

/// The newest approval link emailed to the approver.
fn approval_link(mail: &MailFake) -> String {
    let sent = mail.sent::<app::mail::Email>();
    let url = sent
        .iter()
        .rev()
        .filter_map(|s| s.mailable().cta_url.clone())
        .find(|url| url.contains("/t/"))
        .expect("approval email");
    url[url.find("/t/").unwrap()..].to_owned()
}

fn approver_emails(mail: &MailFake) -> usize {
    mail.sent::<app::mail::Email>()
        .iter()
        .filter(|s| s.has_to("pat@client.test"))
        .count()
}

async fn latest(setup: &TimesheetSetup) -> laravel::Result<Timesheet> {
    Ok(Timesheet::query()
        .filter(Timesheet::setup_id.eq(setup.id))
        .order_by(Timesheet::revision.desc())
        .first()
        .await?
        .expect("timesheet"))
}

async fn audited(action: &str) -> laravel::Result<i64> {
    Ok(db::query!("SELECT count(*) FROM audit_events WHERE action = {action}")
        .scalar()
        .await?
        .unwrap_or(0))
}

#[laravel::test]
async fn a_contractor_submits_and_the_approver_approves_from_the_link(app: Application) -> laravel::Result<()> {
    app.travel_to(monday());
    let mail = mail::fake();
    let (org, _) = organisation(&app, "acme").await?;
    let jane = placed_contractor(&org, &org.owner, "Jane Citizen", "jane@example.com").await?;

    let setup = enable(&app, &org, &jane).await?;
    assert_eq!(setup.period_end_weekday, 7);
    assert_eq!(setup.expected_quantity, Some(38.0));
    let stored: String = setup.approver_email_encrypted.clone();
    assert!(!stored.contains("client.test"), "approver email is sealed");
    assert_eq!(audited("timesheet.setup_enabled").await?, 1);

    app.get("/timesheets")
        .acting_as(&jane.user)
        .await
        .assert_inertia()
        .component("seeker/Timesheets")
        .has_count("placements", 1);

    save(&app, &jane, &setup, &["8", "7.5", "8", "8", "6.5"]).await;
    let draft = latest(&setup).await?;
    assert_eq!(draft.total, 38.0);
    assert_eq!(draft.status, app::models::TimesheetStatus::Draft);
    assert!(
        draft
            .notes_encrypted
            .as_deref()
            .is_some_and(|n| !n.contains("induction"))
    );

    submit(&app, &jane, &setup).await.assert_redirect();
    assert_eq!(approver_emails(&mail), 1);
    let link = approval_link(&mail);

    app.get(&link)
        .await
        .assert_inertia()
        .component("timesheets/Approve")
        .equals("timesheet.total", "38 hours")
        .equals("timesheet.contractorFirstName", "Jane");

    app.post(&link)
        .form([("decision", "approve")])
        .await
        .assert_redirect_to(&link);

    let approved = latest(&setup).await?;
    assert_eq!(approved.status, app::models::TimesheetStatus::Approved);
    assert!(approved.approved_at.is_some());
    assert_eq!(audited("timesheet.approved").await?, 1);
    assert_eq!(audited("timesheet.submitted").await?, 1);

    // Locked: the contractor can't edit an approved timesheet...
    app.put(format!("/timesheets/{}/{PERIOD_END}", setup.id))
        .acting_as(&jane.user)
        .form([("days[0][date]", "2026-11-30"), ("days[0][quantity]", "12")])
        .await
        .assert_status(409);
    assert_eq!(latest(&setup).await?.total, 38.0);

    app.get("/dashboard/timesheets")
        .acting_as(&org.owner)
        .with_cookies_from(&org.unlocked)
        .await
        .assert_inertia()
        .component("dashboard/Timesheets")
        .has_count("board.approvedThisWeek", 1)
        .has_count("board.awaiting", 0);

    // Audit entries carry IDs, never the approver's or contractor's details.
    let leaked: i64 = db::query!(
        "SELECT count(*) FROM audit_events WHERE target_id LIKE '%@%' OR actor_id LIKE '%@%' OR action LIKE '%@%'"
    )
    .scalar()
    .await?
    .unwrap_or(0);
    assert_eq!(leaked, 0);
    Ok(())
}

#[laravel::test]
async fn a_query_goes_back_and_resubmission_kills_the_old_link(app: Application) -> laravel::Result<()> {
    app.travel_to(monday());
    let mail = mail::fake();
    let (org, _) = organisation(&app, "acme-q").await?;
    let jane = placed_contractor(&org, &org.owner, "Jane Citizen", "jane@example.com").await?;
    let setup = enable(&app, &org, &jane).await?;
    save(&app, &jane, &setup, &["8", "8", "8", "8", "8"]).await;
    submit(&app, &jane, &setup).await.assert_redirect();
    let first = approval_link(&mail);

    app.post(&first)
        .form([("decision", "query"), ("comment", "")])
        .await
        .assert_invalid(&["comment"]);
    app.post(&first)
        .form([("decision", "query"), ("comment", "Friday was a public holiday.")])
        .await
        .assert_redirect();
    assert_eq!(latest(&setup).await?.status, app::models::TimesheetStatus::Queried);
    mail.assert_sent_where::<app::mail::Email>(|sent| {
        sent.has_to("jane@example.com") && sent.subject().contains("queried")
    });

    let page = app
        .get(format!("/timesheets/{}?period={PERIOD_END}", setup.id))
        .acting_as(&jane.user)
        .await
        .assert_inertia();
    page.component("seeker/TimesheetPeriod")
        .equals("revisions.0.decisions.0.comment", "Friday was a public holiday.");

    save(&app, &jane, &setup, &["8", "8", "8", "8", "0"]).await;
    submit(&app, &jane, &setup).await.assert_redirect();
    let second = approval_link(&mail);
    assert_ne!(first, second);

    app.get(&first)
        .await
        .assert_inertia()
        .component("timesheets/Closed")
        .equals("reason", "completed");
    app.post(&first)
        .form([("decision", "approve")])
        .await
        .assert_status(409);

    app.post(&second)
        .form([("decision", "approve")])
        .await
        .assert_redirect();
    let sheet = latest(&setup).await?;
    assert_eq!(
        (sheet.status, sheet.total),
        (app::models::TimesheetStatus::Approved, 32.0)
    );
    Ok(())
}

#[laravel::test]
async fn approval_links_are_single_use_and_expire(app: Application) -> laravel::Result<()> {
    app.travel_to(monday());
    let mail = mail::fake();
    let (org, _) = organisation(&app, "acme-x").await?;
    let jane = placed_contractor(&org, &org.owner, "Jane Citizen", "jane@example.com").await?;
    let setup = enable(&app, &org, &jane).await?;
    save(&app, &jane, &setup, &["8"]).await;
    submit(&app, &jane, &setup).await.assert_redirect();
    let link = approval_link(&mail);

    app.post(&link).form([("decision", "approve")]).await.assert_redirect();
    app.post(&link)
        .form([("decision", "query"), ("comment", "Changed my mind")])
        .await
        .assert_status(409);
    app.get(&link)
        .await
        .assert_inertia()
        .component("timesheets/Closed")
        .equals("reason", "completed");
    let decided = TimesheetApproval::query().first().await?.expect("approval");
    assert_eq!(decided.decision.as_deref(), Some("approved"));

    app.get("/t/not-a-real-token")
        .await
        .assert_inertia()
        .component("timesheets/Closed")
        .equals("reason", "invalid");

    // A fresh period, left unanswered past 14 days...
    let bob = placed_contractor(&org, &org.owner, "Bob Builder", "bob@example.com").await?;
    let bob_setup = enable(&app, &org, &bob).await?;
    save(&app, &bob, &bob_setup, &["8"]).await;
    submit(&app, &bob, &bob_setup).await.assert_redirect();
    let stale = approval_link(&mail);
    assert_ne!(stale, link);

    app.travel_to("2026-12-21T02:00:00Z".parse::<Timestamp>().unwrap());
    app.get(&stale)
        .await
        .assert_inertia()
        .component("timesheets/Closed")
        .equals("reason", "expired");
    app.post(&stale)
        .form([("decision", "approve")])
        .await
        .assert_status(409);
    assert_eq!(
        latest(&bob_setup).await?.status,
        app::models::TimesheetStatus::Submitted
    );
    Ok(())
}

#[laravel::test]
async fn the_approver_page_shows_no_rates_and_no_other_contractors(app: Application) -> laravel::Result<()> {
    app.travel_to(monday());
    let mail = mail::fake();
    let (org, _) = organisation(&app, "acme-p").await?;
    let jane = placed_contractor(&org, &org.owner, "Jane Citizen", "jane@example.com").await?;
    let other = placed_contractor(&org, &org.owner, "Oscar Otherperson", "oscar@example.com").await?;
    let other_setup = enable(&app, &org, &other).await?;
    save(&app, &other, &other_setup, &["9", "9"]).await;
    let setup = enable(&app, &org, &jane).await?;
    save(&app, &jane, &setup, &["8", "7.5"]).await;
    submit(&app, &jane, &setup).await.assert_redirect();
    let link = approval_link(&mail);

    let response = app.get(&link).await;
    response
        .assert_inertia()
        .component("timesheets/Approve")
        .equals("token", link.trim_start_matches("/t/"))
        .scope("timesheet", |t| {
            t.equals("orgName", "acme-p")
                .equals("contractorFirstName", "Jane")
                .equals("roleTitle", "Cleared analyst")
                .equals("period", "Mon 30 Nov – Sun 6 Dec 2026")
                .equals("unit", "hours")
                .equals("total", "15.5 hours")
                .has("expiresAt")
                .has_count("days", 7)
                .each("days", |day| day.has("date").has("label").has("quantity").has("note"))
        });

    let body = response.text().to_lowercase();
    for hidden in [
        "citizen",
        "jane@example.com",
        "oscar",
        "otherperson",
        "pat@client.test",
        "rate",
        "38",
        "salary",
    ] {
        assert!(!body.contains(hidden), "approver page leaked {hidden:?}");
    }
    assert!(body.contains("site induction"));

    mail.assert_sent_where::<app::mail::Email>(|sent| {
        sent.has_to("pat@client.test")
            && sent.html().is_some_and(|html| {
                let html = html.to_lowercase();
                html.contains("15.5 hours") && !html.contains("citizen") && !html.contains("oscar")
            })
    });
    Ok(())
}

#[laravel::test]
async fn reminders_fire_once_each(app: Application) -> laravel::Result<()> {
    use app::jobs::timesheets::{queue_approver_reminders, queue_contractor_reminders};

    let mail = mail::fake();
    // Sunday 6 December in Sydney: the period's last day.
    app.travel_to("2026-12-05T23:00:00Z".parse::<Timestamp>().unwrap());
    let (org, key) = organisation(&app, "acme-r").await?;
    let jane = placed_contractor(&org, &org.owner, "Jane Citizen", "jane@example.com").await?;
    let setup = enable(&app, &org, &jane).await?;
    let to_jane = |mail: &MailFake, needle: &str| {
        mail.sent::<app::mail::Email>()
            .iter()
            .filter(|s| s.has_to("jane@example.com") && s.subject().contains(needle))
            .count()
    };

    queue_contractor_reminders().await?;
    queue_contractor_reminders().await?;
    assert_eq!(to_jane(&mail, "due today"), 1);
    assert_eq!(to_jane(&mail, "overdue"), 0);

    // Tuesday 8 December: two days after the period ended, still nothing submitted.
    app.travel_to("2026-12-07T23:00:00Z".parse::<Timestamp>().unwrap());
    queue_contractor_reminders().await?;
    queue_contractor_reminders().await?;
    app.travel_to("2026-12-08T23:00:00Z".parse::<Timestamp>().unwrap());
    queue_contractor_reminders().await?;
    assert_eq!(to_jane(&mail, "due today"), 1);
    assert_eq!(to_jane(&mail, "overdue"), 1);

    // Submitted on Wednesday; the approver is reminded at two and four days, once each.
    save(&app, &jane, &setup, &["8", "8"]).await;
    submit(&app, &jane, &setup).await.assert_redirect();
    assert_eq!(approver_emails(&mail), 1);
    queue_contractor_reminders().await?;
    assert_eq!(to_jane(&mail, "overdue"), 1);

    let reminders = |mail: &MailFake| {
        mail.sent::<app::mail::Email>()
            .iter()
            .filter(|s| s.has_to("pat@client.test") && s.subject().starts_with("Reminder:"))
            .count()
    };
    app.travel_to("2026-12-09T23:00:00Z".parse::<Timestamp>().unwrap());
    queue_approver_reminders().await?;
    assert_eq!(reminders(&mail), 0);

    app.travel_to("2026-12-11T00:00:00Z".parse::<Timestamp>().unwrap());
    queue_approver_reminders().await?;
    queue_approver_reminders().await?;
    assert_eq!(reminders(&mail), 1);

    app.travel_to("2026-12-13T00:00:00Z".parse::<Timestamp>().unwrap());
    queue_approver_reminders().await?;
    queue_approver_reminders().await?;
    app.travel_to("2026-12-15T00:00:00Z".parse::<Timestamp>().unwrap());
    queue_approver_reminders().await?;
    assert_eq!(reminders(&mail), 2);

    // After both reminders the recruiter's board flags it.
    let unlocked = unlock(&app, &org.owner, &key).await;
    app.get("/dashboard/timesheets")
        .acting_as(&org.owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .has_count("board.awaiting", 1)
        .equals("board.awaiting.0.escalated", true);
    Ok(())
}

#[laravel::test]
async fn corrections_create_revisions_that_need_reapproval(app: Application) -> laravel::Result<()> {
    app.travel_to(monday());
    let mail = mail::fake();
    let (org, _) = organisation(&app, "acme-v").await?;
    let jane = placed_contractor(&org, &org.owner, "Jane Citizen", "jane@example.com").await?;
    let setup = enable(&app, &org, &jane).await?;
    save(&app, &jane, &setup, &["8", "8"]).await;
    submit(&app, &jane, &setup).await.assert_redirect();
    app.post(approval_link(&mail))
        .form([("decision", "approve")])
        .await
        .assert_redirect();

    app.post(format!("/timesheets/{}/{PERIOD_END}/revisions", setup.id))
        .acting_as(&jane.user)
        .await
        .assert_redirect();
    app.post(format!("/timesheets/{}/{PERIOD_END}/revisions", setup.id))
        .acting_as(&jane.user)
        .await
        .assert_status(409);
    let correction = latest(&setup).await?;
    assert_eq!(correction.revision, 2);
    assert_eq!(correction.status, app::models::TimesheetStatus::Draft);

    save(&app, &jane, &setup, &["8", "8", "4"]).await;
    submit(&app, &jane, &setup).await.assert_redirect();
    app.post(approval_link(&mail))
        .form([("decision", "approve")])
        .await
        .assert_redirect();

    let history = Timesheet::query()
        .filter(Timesheet::setup_id.eq(setup.id))
        .order_by(Timesheet::revision.asc())
        .get()
        .await?;
    assert_eq!(history.len(), 2);
    assert_eq!((history[0].revision, history[0].total), (1, 16.0));
    assert_eq!((history[1].revision, history[1].total), (2, 20.0));
    assert!(
        history
            .iter()
            .all(|t| t.status == app::models::TimesheetStatus::Approved)
    );
    assert_eq!(audited("timesheet.revision_created").await?, 1);

    app.get(format!("/timesheets/{}?period={PERIOD_END}", setup.id))
        .acting_as(&jane.user)
        .await
        .assert_inertia()
        .has_count("revisions", 2)
        .equals("revisions.0.revision", 2)
        .equals("revisions.1.total", 16.0);
    Ok(())
}

#[laravel::test]
async fn the_csv_export_lists_approved_quantities_without_rates(app: Application) -> laravel::Result<()> {
    app.travel_to(monday());
    let mail = mail::fake();
    let (org, _) = organisation(&app, "acme-c").await?;
    let jane = placed_contractor(&org, &org.owner, "Jane Citizen", "jane@example.com").await?;
    let bob = placed_contractor(&org, &org.owner, "Bob Builder", "bob@example.com").await?;
    let setup = enable(&app, &org, &jane).await?;
    let bob_setup = enable(&app, &org, &bob).await?;
    save(&app, &jane, &setup, &["8", "7.5"]).await;
    submit(&app, &jane, &setup).await.assert_redirect();
    app.post(approval_link(&mail))
        .form([("decision", "approve")])
        .await
        .assert_redirect();
    // Bob's is still waiting, so it isn't exported...
    save(&app, &bob, &bob_setup, &["8"]).await;
    submit(&app, &bob, &bob_setup).await.assert_redirect();

    let export = app
        .get(format!("/dashboard/timesheets/export?period={PERIOD_END}"))
        .acting_as(&org.owner)
        .with_cookies_from(&org.unlocked)
        .await;
    export
        .assert_ok()
        .assert_header_contains("content-type", "text/csv")
        .assert_header_contains("content-disposition", "approved-timesheets-2026-12-06.csv");
    let approved_at = latest(&setup)
        .await?
        .approved_at
        .expect("approved")
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let lines: Vec<String> = export.text().lines().map(str::to_owned).collect();
    assert_eq!(
        lines,
        vec![
            "\"contractor\",\"role\",\"period_start\",\"period_end\",\"quantity\",\"unit\",\"revision\",\"approver\",\"approved_at\"".to_owned(),
            format!(
                "\"Jane Citizen\",\"Cleared analyst\",\"2026-11-30\",\"2026-12-06\",\"15.5\",\"hours\",\"1\",\"Pat Approver\",\"{approved_at}\""
            ),
        ]
    );
    assert!(!export.text().to_lowercase().contains("rate"));
    assert_eq!(audited("timesheet.export.csv").await?, 1);
    Ok(())
}

#[laravel::test]
async fn roles_and_tenants_are_enforced(app: Application) -> laravel::Result<()> {
    app.travel_to(monday());
    let mail = mail::fake();
    let (org, key) = organisation(&app, "acme-t").await?;
    let jane = placed_contractor(&org, &org.owner, "Jane Citizen", "jane@example.com").await?;
    let setup_path = format!("/dashboard/submissions/{}/timesheet-setup", jane.submission_id);

    // A reviewer has no timesheet access; compliance can view and export but not set up.
    let reviewer = member(org.id, "reviewer@acme-t.test", OrgRole::Reviewer).await?;
    let reviewer_session = unlock(&app, &reviewer, &key).await;
    app.get("/dashboard/timesheets")
        .acting_as(&reviewer)
        .with_cookies_from(&reviewer_session)
        .await
        .assert_status(403);
    app.put(&setup_path)
        .acting_as(&reviewer)
        .with_cookies_from(&reviewer_session)
        .form(setup_form())
        .await
        .assert_status(403);

    let compliance = member(org.id, "compliance@acme-t.test", OrgRole::Compliance).await?;
    let compliance_session = unlock(&app, &compliance, &key).await;
    app.put(&setup_path)
        .acting_as(&compliance)
        .with_cookies_from(&compliance_session)
        .form(setup_form())
        .await
        .assert_status(403);

    // A recruiter manages only their own roles' placements.
    let recruiter = member(org.id, "recruiter@acme-t.test", OrgRole::Recruiter).await?;
    let recruiter_session = unlock(&app, &recruiter, &key).await;
    app.put(&setup_path)
        .acting_as(&recruiter)
        .with_cookies_from(&recruiter_session)
        .form(setup_form())
        .await
        .assert_status(404);
    let own = placed_contractor(&org, &recruiter, "Rhea Recruited", "rhea@example.com").await?;
    app.put(format!("/dashboard/submissions/{}/timesheet-setup", own.submission_id))
        .acting_as(&recruiter)
        .with_cookies_from(&recruiter_session)
        .form(setup_form())
        .await
        .assert_redirect();

    // Only placed applications.
    let not_placed = placed_contractor(&org, &org.owner, "Una Placed", "una@example.com").await?;
    let id = not_placed.submission_id;
    db::query!("UPDATE submissions SET status = 'offer' WHERE id = {id}")
        .update()
        .await?;
    app.put(format!("/dashboard/submissions/{id}/timesheet-setup"))
        .acting_as(&org.owner)
        .with_cookies_from(&org.unlocked)
        .form(setup_form())
        .await
        .assert_status(409);

    let setup = enable(&app, &org, &jane).await?;
    save(&app, &jane, &setup, &["8"]).await;
    submit(&app, &jane, &setup).await.assert_redirect();
    app.post(approval_link(&mail))
        .form([("decision", "approve")])
        .await
        .assert_redirect();

    app.get("/dashboard/timesheets")
        .acting_as(&compliance)
        .with_cookies_from(&compliance_session)
        .await
        .assert_inertia()
        .equals("canManage", false)
        .has_count("board.approvedThisWeek", 1);
    let export = app
        .get(format!("/dashboard/timesheets/export?period={PERIOD_END}"))
        .acting_as(&compliance)
        .with_cookies_from(&compliance_session)
        .await;
    export.assert_ok();
    assert_eq!(export.text().lines().count(), 2);
    app.get(format!("/dashboard/timesheets/export?period={PERIOD_END}"))
        .acting_as(&reviewer)
        .with_cookies_from(&reviewer_session)
        .await
        .assert_status(403);
    // The recruiter's export holds only their own placement, which has nothing approved.
    let theirs = app
        .get(format!("/dashboard/timesheets/export?period={PERIOD_END}"))
        .acting_as(&recruiter)
        .with_cookies_from(&recruiter_session)
        .await;
    assert_eq!(theirs.text().lines().count(), 1);

    // Another organisation sees nothing and can't touch the placement.
    let (globex, _) = organisation(&app, "globex-t").await?;
    app.put(&setup_path)
        .acting_as(&globex.owner)
        .with_cookies_from(&globex.unlocked)
        .form(setup_form())
        .await
        .assert_status(404);
    app.get("/dashboard/timesheets")
        .acting_as(&globex.owner)
        .with_cookies_from(&globex.unlocked)
        .await
        .assert_inertia()
        .has_count("board.approvedThisWeek", 0)
        .has_count("board.configured", 0);
    let foreign = app
        .get(format!("/dashboard/timesheets/export?period={PERIOD_END}"))
        .acting_as(&globex.owner)
        .with_cookies_from(&globex.unlocked)
        .await;
    assert_eq!(foreign.text().lines().count(), 1);
    app.post("/dashboard/timesheets/reminders")
        .acting_as(&globex.owner)
        .with_cookies_from(&globex.unlocked)
        .form([("missing[]", format!("{}:{PERIOD_END}", setup.id))])
        .await
        .assert_status(404);

    // Another job seeker can't open or write Jane's timesheet; an org user isn't a contractor.
    let stranger = create!(User::factory() { email: "stranger@example.com" }).await?;
    let stranger_ctx = require_candidate(Some(&stranger)).await?;
    keys::insert_vault_key(NewVault::active(
        "candidate",
        stranger_ctx.candidate_account_id,
        &random_bytes::<32>(),
    ))
    .await?;
    app.get(format!("/timesheets/{}", setup.id))
        .acting_as(&stranger)
        .await
        .assert_status(404);
    app.put(format!("/timesheets/{}/{PERIOD_END}", setup.id))
        .acting_as(&stranger)
        .form([("days[0][date]", "2026-11-30"), ("days[0][quantity]", "8")])
        .await
        .assert_status(404);
    app.get("/timesheets").acting_as(&org.owner).await.assert_status(403);
    let _ = &jane.ctx;
    Ok(())
}

#[laravel::test]
async fn bulk_reminders_reach_contractors_and_approvers_once_a_day(app: Application) -> laravel::Result<()> {
    app.travel_to(monday());
    let mail = mail::fake();
    let (org, _) = organisation(&app, "acme-b").await?;
    let jane = placed_contractor(&org, &org.owner, "Jane Citizen", "jane@example.com").await?;
    let bob = placed_contractor(&org, &org.owner, "Bob Builder", "bob@example.com").await?;
    let jane_setup = enable(&app, &org, &jane).await?;
    let bob_setup = enable(&app, &org, &bob).await?;
    save(&app, &bob, &bob_setup, &["8"]).await;
    submit(&app, &bob, &bob_setup).await.assert_redirect();
    let bob_sheet = latest(&bob_setup).await?;

    let board = app
        .get("/dashboard/timesheets")
        .acting_as(&org.owner)
        .with_cookies_from(&org.unlocked)
        .await
        .assert_inertia();
    board
        .has_count("board.missing", 1)
        .equals("board.missing.0.setupId", jane_setup.id.to_string())
        .has_count("board.awaiting", 1);

    let remind = async || {
        app.post("/dashboard/timesheets/reminders")
            .acting_as(&org.owner)
            .with_cookies_from(&org.unlocked)
            .form([
                ("missing[]", format!("{}:{PERIOD_END}", jane_setup.id)),
                ("awaiting[]", bob_sheet.id.to_string()),
            ])
            .await
            .assert_redirect();
    };
    remind().await;
    remind().await;
    let jane_mail = mail
        .sent::<app::mail::Email>()
        .iter()
        .filter(|s| s.has_to("jane@example.com"))
        .count();
    assert_eq!(jane_mail, 1);
    assert_eq!(approver_emails(&mail), 2);
    assert_eq!(audited("timesheet.reminder_sent").await?, 1);
    assert_eq!(audited("timesheet.approval_reminder_sent").await?, 1);
    Ok(())
}

#[laravel::test]
async fn purging_the_submission_purges_its_timesheets(app: Application) -> laravel::Result<()> {
    app.travel_to(monday());
    let mail = mail::fake();
    let (org, _) = organisation(&app, "acme-d").await?;
    let jane = placed_contractor(&org, &org.owner, "Jane Citizen", "jane@example.com").await?;
    let setup = enable(&app, &org, &jane).await?;
    save(&app, &jane, &setup, &["8"]).await;
    submit(&app, &jane, &setup).await.assert_redirect();
    let link = approval_link(&mail);

    retention::purge_submission(jane.submission_id, ActorType::System, None).await?;

    let remaining: i64 = db::query!(
        "SELECT (SELECT count(*) FROM timesheet_setups) + (SELECT count(*) FROM timesheets)
              + (SELECT count(*) FROM timesheet_approvals)"
    )
    .scalar()
    .await?
    .unwrap_or(0);
    assert_eq!(remaining, 0, "timesheet rows remain");
    let dek = setup.dek_id;
    let shredded: Option<bool> = db::query!("SELECT shredded_at IS NOT NULL FROM data_keys WHERE id = {dek}")
        .scalar()
        .await?;
    assert_eq!(shredded, Some(true));
    app.get(&link)
        .await
        .assert_inertia()
        .component("timesheets/Closed")
        .equals("reason", "invalid");
    Ok(())
}

#[laravel::test]
async fn the_api_reports_status_and_lets_contractors_submit(app: Application) -> laravel::Result<()> {
    use app::api::keys::{Owner, issue};

    app.travel_to(monday());
    let mail = mail::fake();
    let (org, _) = organisation(&app, "acme-a").await?;
    let jane = placed_contractor(&org, &org.owner, "Jane Citizen", "jane@example.com").await?;
    let setup = enable(&app, &org, &jane).await?;

    let crk = random_bytes::<32>().to_vec();
    let account = jane.ctx.candidate_account_id;
    db::query!("DELETE FROM vault_keys WHERE owner_type = 'candidate' AND owner_id = {account}")
        .delete()
        .await?;
    let vault = keys::insert_vault_key(NewVault::active("candidate", account, &crk)).await?;
    let contractor_key = issue(
        Owner::Candidate,
        account,
        &jane.user.id,
        "timesheets",
        &["timesheets:write".to_owned()],
        30,
        &crk,
        vault.id,
        None,
    )
    .await?
    .key;

    let listed = app.get("/api/v1/me/timesheets").token(&contractor_key).await;
    listed.assert_ok();
    assert_eq!(listed.json()["placements"][0]["setupId"], setup.id.to_string());

    let path = format!("/api/v1/me/timesheets/{}/{PERIOD_END}", setup.id);
    app.put(&path)
        .token(&contractor_key)
        .json(json!({ "days": [{ "date": "2026-11-30", "quantity": 25 }] }))
        .await
        .assert_status(422);
    app.put(&path)
        .token(&contractor_key)
        .json(json!({ "days": [{ "date": "2026-11-30", "quantity": 8 }, { "date": "2026-12-01", "quantity": 7.5, "note": "Training" }] }))
        .await
        .assert_status(201)
        .assert_json_path("total", 15.5);
    app.post(format!("{path}/submit"))
        .token(&contractor_key)
        .await
        .assert_ok()
        .assert_json_path("status", "submitted");
    assert_eq!(approver_emails(&mail), 1);

    // Organisation status needs its own scope.
    let org_crk = random_bytes::<32>().to_vec();
    let org_id = org.id;
    db::query!("DELETE FROM vault_keys WHERE owner_type = 'organisation' AND owner_id = {org_id}")
        .delete()
        .await?;
    let org_vault = keys::insert_vault_key(NewVault::active("organisation", org.id, &org_crk)).await?;
    let issue_org = async |scopes: &[&str]| {
        issue(
            Owner::Organisation,
            org.id,
            &org.owner.id,
            "agent",
            &scopes.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            30,
            &org_crk,
            org_vault.id,
            None,
        )
        .await
        .map(|issued| issued.key)
    };
    let reader = issue_org(&["timesheets:read"]).await?;
    let roles_only = issue_org(&["roles:read"]).await?;

    app.get("/api/v1/timesheets")
        .token(&roles_only)
        .await
        .assert_status(403);
    let status = app
        .get(format!("/api/v1/timesheets?period={PERIOD_END}"))
        .token(&reader)
        .await;
    status.assert_ok();
    let rows = status.json()["timesheets"].clone();
    assert_eq!(rows.as_array().map(Vec::len), Some(1));
    assert_eq!(rows[0]["status"], "submitted");
    assert_eq!(rows[0]["quantity"], 15.5);
    assert!(!status.text().to_lowercase().contains("rate"));
    app.get("/api/v1/timesheets")
        .token(&contractor_key)
        .await
        .assert_status(401);

    let spec = app.get("/api/v1/openapi.json").await;
    assert!(spec.json()["paths"]["/timesheets"]["get"].is_object());
    assert!(spec.json()["paths"]["/me/timesheets/{setupId}/{periodEnd}/submit"]["post"].is_object());
    Ok(())
}
