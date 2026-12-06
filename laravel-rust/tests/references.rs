use app::access::guards::{CandidateContext, OrgContext, require_candidate, resolve_org_user};
use app::api::keys::{self as api_keys, Owner};
use app::crypto::keys::{self, KeyMaterial, NewVault};
use app::domain::references::{self, Nomination};
use app::domain::retention;
use app::domain::tokens::referee_link_token;
use app::jobs::queue_referee_reminders;
use app::models::{
    AccessToken, ActorType, Consent, ConsentType, DataKey, JobRequest, Membership, OrgRole, Organisation, Referee,
    RefereeStatus, Submission, TokenPurpose, User,
};
use laravel::db;
use laravel::mail::{self, MailFake};
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use laravel::time::{SignedDuration, Timestamp};
use serde_json::json;

const CONTACT_EMAIL: &str = "boss@gmail.com";
const CONTACT_PHONE: &str = "0400 123 456";

struct Org {
    owner: User,
    org: Organisation,
    key: String,
    crk: Vec<u8>,
    vault_id: Uuid,
}

async fn org(slug: &str) -> laravel::Result<Org> {
    let owner = create!(User::factory().org() { email: format!("owner@{slug}.test") }).await?;
    let org = create!(Organisation { name: slug, slug: slug }).await?;
    let (org_id, user_id) = (org.id, owner.id.clone());
    create!(Membership {
        org_id,
        user_id: &user_id,
        role: OrgRole::Owner
    })
    .await?;
    let key = app::crypto::vault::generate_customer_key();
    let crk = app::crypto::vault::parse_customer_key(&key).expect("key").to_vec();
    let vault = keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;
    Ok(Org {
        owner,
        org,
        key,
        crk,
        vault_id: vault.id,
    })
}

async fn member(org: &Org, role: OrgRole, email: &str) -> laravel::Result<User> {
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

async fn ctx(user: &User) -> OrgContext {
    resolve_org_user(Some(user), None).await.expect("org context")
}

struct Application {
    seeker: User,
    candidate: CandidateContext,
    submission: Submission,
}

/// A job seeker's application to a role the owner created, at the given stage.
async fn application(org: &Org, status: &str) -> laravel::Result<Application> {
    let seeker = create!(User::factory() { name: "Casey Candidate", email: "casey@example.com" }).await?;
    let candidate = require_candidate(Some(&seeker)).await?;
    let (org_id, by) = (org.org.id, org.owner.id.clone());
    let role = create!(JobRequest {
        org_id,
        created_by: &by,
        title: "Cleared analyst"
    })
    .await?;
    let (role_id, account, at): (Uuid, Uuid, laravel::time::Timestamp) =
        (role.id, candidate.candidate_account_id, laravel::now().into());
    let id: Uuid = db::query!(
        "INSERT INTO submissions (request_id, candidate_account_id, status, submitted_at)
         VALUES ({role_id}, {account}, {status}, {at}) RETURNING id"
    )
    .scalar()
    .await?
    .expect("submission");
    Ok(Application {
        seeker,
        candidate,
        submission: Submission::find(id).await?.expect("submission"),
    })
}

fn nomination(email: &str, organisation: &str) -> Nomination {
    Nomination {
        name: "Riley Referee".into(),
        relationship: "Former manager".into(),
        organisation: organisation.into(),
        email: email.into(),
        phone: Some(CONTACT_PHONE.into()),
        consent: true,
    }
}

/// References requested and one referee nominated, with the raw link the referee was emailed.
async fn nominated(org: &Org, app: &Application) -> laravel::Result<(Referee, String)> {
    references::request(&ctx(&org.owner).await, app.submission.id).await?;
    let id = references::nominate(
        &app.candidate,
        app.submission.id,
        nomination(CONTACT_EMAIL, "Department of Defence"),
    )
    .await?;
    let referee = Referee::find(id).await?.expect("referee");
    let (raw, _) = referee_link_token(referee.access_token_id.expect("token"));
    Ok((referee, raw))
}

fn last_code(mail: &MailFake) -> String {
    mail.sent::<app::mail::Email>()
        .iter()
        .rev()
        .find_map(|sent| sent.mailable().code.clone())
        .expect("a code was emailed")
}

fn emails_to(mail: &MailFake, to: &str) -> usize {
    mail.sent::<app::mail::Email>()
        .iter()
        .filter(|sent| sent.mailable().to == to)
        .count()
}

fn assert_no_contact_details(body: &str) {
    assert!(!body.contains(CONTACT_EMAIL), "referee email leaked: {body}");
    assert!(!body.contains(CONTACT_PHONE), "referee phone leaked: {body}");
    assert!(!body.contains("contact"), "contact field leaked: {body}");
}

async fn unlock(app: &laravel::Application, user: &User, org: &Org) -> laravel::testing::TestResponse {
    let unlocked = app
        .post("/vault/unlock")
        .acting_as(user)
        .json(json!({ "encryptionKey": org.key }))
        .await;
    unlocked.assert_redirect();
    unlocked
}

// --- Stage gate and consent ---------------------------------------------------------------

#[laravel::test]
async fn references_can_only_be_requested_from_interview_onwards(_app: laravel::Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let early = application(&acme, "shortlisted").await?;
    let owner = ctx(&acme.owner).await;

    let refused = references::request(&owner, early.submission.id)
        .await
        .expect_err("gated");
    assert_eq!(refused.status().as_u16(), 422);
    assert_eq!(
        db::query!("SELECT count(*) FROM reference_requests")
            .scalar::<i64>()
            .await?,
        Some(0)
    );

    let id = early.submission.id;
    db::query!("UPDATE submissions SET status = 'interview' WHERE id = {id}")
        .update()
        .await?;
    references::request(&owner, id).await?;
    let again = references::request(&owner, id).await.expect_err("once");
    assert_eq!(again.status().as_u16(), 409);
    Ok(())
}

#[laravel::test]
async fn the_candidate_is_told_and_nominates_from_their_application(app: laravel::Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = org("acme").await?;
    let application = application(&acme, "interview").await?;
    let page = format!("/applications/{}/referees", application.submission.id);

    app.get(&page).acting_as(&application.seeker).await.assert_status(404);
    references::request(&ctx(&acme.owner).await, application.submission.id).await?;
    assert_eq!(emails_to(&mail, "casey@example.com"), 1);

    app.get(&page)
        .acting_as(&application.seeker)
        .await
        .assert_inertia()
        .component("seeker/Referees")
        .equals("application.roleTitle", "Cleared analyst")
        .has_count("application.referees", 0);

    // Consent is required before anything is stored or sent...
    app.post(&page)
        .acting_as(&application.seeker)
        .form([
            ("name", "Riley Referee"),
            ("relationship", "Former manager"),
            ("organisation", "Department of Defence"),
            ("email", CONTACT_EMAIL),
        ])
        .await
        .assert_invalid(&["consent"]);
    assert_eq!(Referee::query().count().await?, 0);
    assert_eq!(emails_to(&mail, CONTACT_EMAIL), 0);
    assert!(
        references::nominate(
            &application.candidate,
            application.submission.id,
            Nomination {
                consent: false,
                ..nomination(CONTACT_EMAIL, "Acme")
            }
        )
        .await
        .is_err()
    );

    app.post(&page)
        .acting_as(&application.seeker)
        .form([
            ("name", "Riley Referee"),
            ("relationship", "Former manager"),
            ("organisation", "Department of Defence"),
            ("email", CONTACT_EMAIL),
            ("phone", CONTACT_PHONE),
            ("consent", "yes"),
        ])
        .await
        .assert_redirect();

    let referee = Referee::query().first().await?.expect("referee");
    assert_eq!(referee.status, RefereeStatus::Requested);
    assert!(
        referee
            .contact_encrypted
            .as_deref()
            .is_some_and(|c| !c.contains(CONTACT_EMAIL))
    );
    let token = AccessToken::find(referee.access_token_id.expect("token"))
        .await?
        .expect("token");
    assert_eq!(token.purpose, TokenPurpose::RefereeLink);
    assert_ne!(token.recipient_email, CONTACT_EMAIL);

    let consents = Consent::query()
        .filter(Consent::submission_id.eq(application.submission.id) & Consent::kind.eq(ConsentType::Referee))
        .count()
        .await?;
    assert_eq!(consents, 1);
    mail.assert_sent_where::<app::mail::Email>(|sent| {
        sent.mailable().to == CONTACT_EMAIL && sent.mailable().cta_url.as_deref().is_some_and(|u| u.contains("/ref/"))
    });
    Ok(())
}

#[laravel::test]
async fn candidates_only_reach_their_own_applications(app: laravel::Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let application = application(&acme, "interview").await?;
    let (referee, _) = nominated(&acme, &application).await?;
    let stranger = create!(User::factory() { email: "stranger@example.com" }).await?;

    app.get(format!("/applications/{}/referees", application.submission.id))
        .acting_as(&stranger)
        .await
        .assert_status(404);
    app.delete(format!("/referees/{}", referee.id))
        .acting_as(&stranger)
        .await
        .assert_status(404);
    app.get(format!("/applications/{}/referees", application.submission.id))
        .acting_as(&acme.owner)
        .await
        .assert_status(403);
    Ok(())
}

// --- The referee's link -------------------------------------------------------------------

#[laravel::test]
async fn a_referee_verifies_answers_and_the_link_closes(app: laravel::Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = org("acme").await?;
    let application = application(&acme, "interview").await?;
    let (referee, raw) = nominated(&acme, &application).await?;

    app.get(format!("/ref/{raw}"))
        .await
        .assert_inertia()
        .component("references/Verify")
        .equals("candidateName", "Casey Candidate")
        .equals("roleTitle", "Cleared analyst")
        .equals("orgName", "acme")
        .equals("maskedEmail", "b***@g***.com");
    assert_eq!(
        Referee::find(referee.id).await?.expect("r").status,
        RefereeStatus::Opened
    );

    // Nothing is visible before the code...
    app.get(format!("/ref/{raw}/respond"))
        .await
        .assert_redirect_to(format!("/ref/{raw}"));
    // ...and a referee token never opens the request-link flow.
    app.get(format!("/r/{raw}"))
        .await
        .assert_inertia()
        .component("links/Closed")
        .equals("reason", "invalid");

    app.post(format!("/ref/{raw}/code")).await.assert_redirect();
    let code = last_code(&mail);
    mail.assert_sent_where::<app::mail::Email>(|sent| {
        sent.mailable().to == CONTACT_EMAIL && sent.mailable().code.is_some()
    });
    app.post(format!("/ref/{raw}/verify"))
        .form([("code", "000000")])
        .await
        .assert_invalid(&["code"]);
    let verified = app
        .post(format!("/ref/{raw}/verify"))
        .form([("code", code.as_str())])
        .await;
    verified.assert_redirect_to(format!("/ref/{raw}/respond"));
    assert_eq!(
        Referee::find(referee.id).await?.expect("r").status,
        RefereeStatus::Verified
    );

    app.get(format!("/ref/{raw}/respond"))
        .with_cookies_from(&verified)
        .await
        .assert_inertia()
        .component("references/Respond")
        .has_count("questions", 6);

    // A missing required answer is refused and the link stays open...
    app.post(format!("/ref/{raw}/respond"))
        .with_cookies_from(&verified)
        .form([("answers[capacity]", "Line manager")])
        .await
        .assert_status(422);

    app.post(format!("/ref/{raw}/respond"))
        .with_cookies_from(&verified)
        .form([
            ("answers[capacity]", "I managed Casey for two years."),
            ("answers[dates]", "2022 to 2024"),
            ("answers[strengths]", "Calm under pressure"),
            ("answers[development]", "Delegation"),
            ("answers[rehire]", "yes"),
        ])
        .await
        .assert_redirect_to("/ref/done?outcome=responded");

    let referee = Referee::find(referee.id).await?.expect("referee");
    assert_eq!(referee.status, RefereeStatus::Responded);
    let encrypted = referee.response_encrypted.clone().expect("sealed answers");
    assert!(!encrypted.contains("Calm under pressure"));
    let dek = referee.response_dek_id.expect("key");
    assert!(
        keys::decrypt_field(&encrypted, dek, &KeyMaterial::default())
            .await
            .is_err()
    );
    assert!(
        keys::decrypt_field(&encrypted, dek, &KeyMaterial::crk(acme.crk.clone()))
            .await?
            .contains("Calm under pressure")
    );

    // Submitting expired the link...
    let token = AccessToken::find(referee.access_token_id.expect("token"))
        .await?
        .expect("token");
    assert!(token.consumed_at.is_some());
    app.get(format!("/ref/{raw}"))
        .await
        .assert_inertia()
        .component("references/Closed")
        .equals("reason", "completed");
    app.post(format!("/ref/{raw}/respond"))
        .with_cookies_from(&verified)
        .form([("answers[capacity]", "again")])
        .await
        .assert_redirect_to(format!("/ref/{raw}"));
    app.post(format!("/ref/{raw}/code")).await.assert_status(422);
    Ok(())
}

#[laravel::test]
async fn a_referee_can_decline(app: laravel::Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = org("acme").await?;
    let application = application(&acme, "offer").await?;
    let (referee, raw) = nominated(&acme, &application).await?;

    app.post(format!("/ref/{raw}/decline"))
        .await
        .assert_redirect_to(format!("/ref/{raw}"));

    app.post(format!("/ref/{raw}/code")).await;
    let verified = app
        .post(format!("/ref/{raw}/verify"))
        .form([("code", last_code(&mail).as_str())])
        .await;
    app.post(format!("/ref/{raw}/decline"))
        .with_cookies_from(&verified)
        .await
        .assert_redirect_to("/ref/done?outcome=declined");

    let referee = Referee::find(referee.id).await?.expect("referee");
    assert_eq!(referee.status, RefereeStatus::Declined);
    assert!(referee.response_encrypted.is_none());
    app.get(format!("/ref/{raw}"))
        .await
        .assert_inertia()
        .component("references/Closed")
        .equals("reason", "completed");
    Ok(())
}

#[laravel::test]
async fn the_candidate_can_withdraw_a_referee_before_they_respond(app: laravel::Application) -> laravel::Result<()> {
    let _mail = mail::fake();
    let acme = org("acme").await?;
    let application = application(&acme, "interview").await?;
    let (referee, raw) = nominated(&acme, &application).await?;

    app.delete(format!("/referees/{}", referee.id))
        .acting_as(&application.seeker)
        .await
        .assert_redirect();

    let withdrawn = Referee::find(referee.id).await?.expect("referee");
    assert_eq!(withdrawn.status, RefereeStatus::Withdrawn);
    assert!(withdrawn.contact_encrypted.is_none());
    let dek = DataKey::find(referee.contact_dek_id.expect("key")).await?.expect("key");
    assert!(dek.shredded_at.is_some());
    app.get(format!("/ref/{raw}"))
        .await
        .assert_inertia()
        .component("references/Closed")
        .equals("reason", "revoked");

    app.delete(format!("/referees/{}", referee.id))
        .acting_as(&application.seeker)
        .await
        .assert_status(409);
    Ok(())
}

// --- Reminders ----------------------------------------------------------------------------

#[laravel::test]
async fn reminders_go_at_two_and_five_days_then_stop(app: laravel::Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = org("acme").await?;
    let application = application(&acme, "interview").await?;
    let start: Timestamp = laravel::now().into();
    let at = |hours: i64| start.checked_add(SignedDuration::from_hours(hours)).expect("time");
    let (referee, _) = nominated(&acme, &application).await?;
    assert_eq!(emails_to(&mail, CONTACT_EMAIL), 1);

    app.travel_to(at(24));
    assert_eq!(queue_referee_reminders().await?, 0);

    app.travel_to(at(49));
    assert_eq!(queue_referee_reminders().await?, 1);
    assert_eq!(emails_to(&mail, CONTACT_EMAIL), 2);
    assert_eq!(queue_referee_reminders().await?, 0);

    app.travel_to(at(97));
    assert_eq!(queue_referee_reminders().await?, 0);

    app.travel_to(at(121));
    assert_eq!(queue_referee_reminders().await?, 1);
    assert_eq!(emails_to(&mail, CONTACT_EMAIL), 3);

    app.travel_to(at(217));
    assert_eq!(queue_referee_reminders().await?, 0);
    assert_eq!(emails_to(&mail, CONTACT_EMAIL), 3);

    let referee = Referee::find(referee.id).await?.expect("referee");
    assert_eq!(referee.reminders_sent, 2);
    Ok(())
}

#[laravel::test]
async fn responded_and_withdrawn_referees_get_no_reminders(app: laravel::Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = org("acme").await?;
    let application = application(&acme, "interview").await?;
    let start: Timestamp = laravel::now().into();
    let at = |hours: i64| start.checked_add(SignedDuration::from_hours(hours)).expect("time");
    let (referee, _) = nominated(&acme, &application).await?;
    references::withdraw(&application.candidate, referee.id).await?;

    app.travel_to(at(72));
    assert_eq!(queue_referee_reminders().await?, 0);
    assert_eq!(emails_to(&mail, CONTACT_EMAIL), 1);

    // An unanswered link past its expiry shows as expired and gets nothing more...
    let second = references::nominate(
        &application.candidate,
        application.submission.id,
        nomination("ref2@acme.com.au", "Acme"),
    )
    .await?;
    app.travel_to(at(432));
    assert_eq!(queue_referee_reminders().await?, 0);
    let view = references::recruiter_view(
        &ctx(&acme.owner).await,
        application.submission.id,
        &KeyMaterial::default(),
    )
    .await?;
    let status = view["referees"]
        .as_array()
        .and_then(|list| list.iter().find(|r| r["id"] == json!(second)))
        .map(|r| r["status"].clone());
    assert_eq!(status, Some(json!("expired")));
    Ok(())
}

// --- No harvesting ------------------------------------------------------------------------

#[laravel::test]
async fn contact_details_never_reach_the_recruiter_page(app: laravel::Application) -> laravel::Result<()> {
    let _mail = mail::fake();
    let acme = org("acme").await?;
    let application = application(&acme, "interview").await?;
    nominated(&acme, &application).await?;
    references::nominate(
        &application.candidate,
        application.submission.id,
        nomination(CONTACT_EMAIL, "Acme Pty Ltd"),
    )
    .await?;

    let unlocked = unlock(&app, &acme.owner, &acme).await;
    let role = application.submission.request_id;
    let page = app
        .get(format!(
            "/dashboard/requests/{role}/submissions/{}",
            application.submission.id
        ))
        .acting_as(&acme.owner)
        .with_cookies_from(&unlocked)
        .header("X-Inertia", "true")
        .await;
    page.assert_ok();
    let body = page.text();
    assert!(body.contains("Riley Referee"));
    assert!(body.contains("Department of Defence"));
    assert!(body.contains("Worth checking"));
    assert_no_contact_details(&body);

    let props = page.json();
    let first = &props["props"]["references"]["referees"][0];
    let flags: Vec<String> = serde_json::from_value(first["flags"].clone())?;
    assert!(flags.iter().any(|f| f.contains("free webmail")));
    assert!(flags.iter().any(|f| f.contains("same email")));
    Ok(())
}

#[laravel::test]
async fn the_api_exposes_status_and_answers_but_never_contact_details(
    app: laravel::Application,
) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = org("acme").await?;
    let application = application(&acme, "interview").await?;
    let (_, raw) = nominated(&acme, &application).await?;

    app.post(format!("/ref/{raw}/code")).await;
    let verified = app
        .post(format!("/ref/{raw}/verify"))
        .form([("code", last_code(&mail).as_str())])
        .await;
    app.post(format!("/ref/{raw}/respond"))
        .with_cookies_from(&verified)
        .form([
            ("answers[capacity]", "Manager"),
            ("answers[dates]", "2023"),
            ("answers[strengths]", "Thorough"),
            ("answers[development]", "Public speaking"),
            ("answers[rehire]", "yes"),
        ])
        .await
        .assert_redirect();

    let key = issue_key(&acme, &acme.owner, &["references:read"]).await?;
    let response = app
        .get(format!("/api/v1/submissions/{}/references", application.submission.id))
        .token(&key)
        .await;
    response.assert_ok();
    assert_no_contact_details(&response.text());
    response
        .assert_json_path("requested", true)
        .assert_json_path("referees.0.status", "responded")
        .assert_json_path("referees.0.name", "Riley Referee")
        .assert_json_path("referees.0.responses.2.answer", "Thorough")
        .assert_json_missing_path("referees.0.email")
        .assert_json_missing_path("referees.0.phone")
        .assert_json_missing_path("audit");

    let spec = app.get("/api/v1/openapi.json").await;
    spec.assert_ok();
    assert!(spec.json()["paths"]["/submissions/{id}/references"]["get"].is_object());

    let without_scope = issue_key(&acme, &acme.owner, &["roles:read"]).await?;
    app.get(format!("/api/v1/submissions/{}/references", application.submission.id))
        .token(&without_scope)
        .await
        .assert_status(403);
    Ok(())
}

async fn issue_key(org: &Org, user: &User, scopes: &[&str]) -> laravel::Result<String> {
    let scopes: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
    Ok(api_keys::issue(
        Owner::Organisation,
        org.org.id,
        &user.id,
        "agent",
        &scopes,
        30,
        &org.crk,
        org.vault_id,
        None,
    )
    .await?
    .key)
}

// --- RBAC and tenant isolation ------------------------------------------------------------

#[laravel::test]
async fn other_tenants_and_unshared_reviewers_see_nothing(app: laravel::Application) -> laravel::Result<()> {
    let _mail = mail::fake();
    let acme = org("acme").await?;
    let globex = org("globex").await?;
    let application = application(&acme, "interview").await?;
    let id = application.submission.id;

    let outsider = references::request(&ctx(&globex.owner).await, id)
        .await
        .expect_err("tenant");
    assert_eq!(outsider.status().as_u16(), 404);
    let reviewer = member(&acme, OrgRole::Reviewer, "reviewer@acme.test").await?;
    let refused = references::request(&ctx(&reviewer).await, id)
        .await
        .expect_err("reviewer");
    assert_eq!(refused.status().as_u16(), 404);
    let colleague = member(&acme, OrgRole::Recruiter, "recruiter@acme.test").await?;
    assert!(references::request(&ctx(&colleague).await, id).await.is_err());

    nominated(&acme, &application).await?;
    assert!(
        references::recruiter_view(&ctx(&globex.owner).await, id, &KeyMaterial::default())
            .await
            .is_err()
    );

    let globex_key = issue_key(&globex, &globex.owner, &["references:read"]).await?;
    app.get(format!("/api/v1/submissions/{id}/references"))
        .token(&globex_key)
        .await
        .assert_status(404);

    app.post(format!("/dashboard/submissions/{id}/reference-requests"))
        .acting_as(&reviewer)
        .await
        .assert_status(403);
    Ok(())
}

#[laravel::test]
async fn only_owners_and_admins_edit_the_questionnaire(app: laravel::Application) -> laravel::Result<()> {
    let _mail = mail::fake();
    let acme = org("acme").await?;
    let recruiter = member(&acme, OrgRole::Recruiter, "recruiter@acme.test").await?;

    app.put("/dashboard/settings/reference-questions")
        .acting_as(&recruiter)
        .json(json!({ "questions": [{ "label": "Hmm?", "kind": "short_text", "required": true }] }))
        .await
        .assert_status(403);

    app.put("/dashboard/settings/reference-questions")
        .acting_as(&acme.owner)
        .json(json!({ "questions": [
            { "label": "How long have you known the candidate?", "kind": "short_text", "required": true },
            { "label": "Would you rehire them?", "kind": "yes_no", "required": false }
        ] }))
        .await
        .assert_redirect();
    let questions = references::questions_for(acme.org.id).await?;
    assert_eq!(questions.len(), 2);
    assert_eq!(questions[0].label, "How long have you known the candidate?");

    // New referees get the org's questions; a different org still has the default...
    let application = application(&acme, "interview").await?;
    let (referee, _) = nominated(&acme, &application).await?;
    assert_eq!(referee.questions.0.len(), 2);
    let globex = org("globex").await?;
    assert_eq!(references::questions_for(globex.org.id).await?.len(), 6);

    app.delete("/dashboard/settings/reference-questions")
        .acting_as(&acme.owner)
        .await
        .assert_redirect();
    assert_eq!(references::questions_for(acme.org.id).await?.len(), 6);
    assert_eq!(Referee::find(referee.id).await?.expect("r").questions.0.len(), 2);
    Ok(())
}

// --- Retention ----------------------------------------------------------------------------

#[laravel::test]
async fn purging_the_application_shreds_its_references(app: laravel::Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = org("acme").await?;
    let application = application(&acme, "interview").await?;
    let (referee, raw) = nominated(&acme, &application).await?;

    app.post(format!("/ref/{raw}/code")).await;
    let verified = app
        .post(format!("/ref/{raw}/verify"))
        .form([("code", last_code(&mail).as_str())])
        .await;
    app.post(format!("/ref/{raw}/respond"))
        .with_cookies_from(&verified)
        .form([
            ("answers[capacity]", "Manager"),
            ("answers[dates]", "2023"),
            ("answers[strengths]", "Thorough"),
            ("answers[development]", "Delegation"),
            ("answers[rehire]", "no"),
        ])
        .await
        .assert_redirect();
    let responded = Referee::find(referee.id).await?.expect("referee");

    retention::purge_submission(application.submission.id, ActorType::System, None).await?;

    let purged = Referee::find(referee.id).await?.expect("referee");
    assert!(purged.purged_at.is_some());
    assert_eq!(purged.name, "redacted");
    assert!(purged.response_encrypted.is_none() && purged.contact_encrypted.is_none());
    for dek in [responded.response_dek_id, responded.contact_dek_id] {
        let key = DataKey::find(dek.expect("key")).await?.expect("key");
        assert!(key.shredded_at.is_some() && key.wrapped_key.is_none());
    }
    let token = AccessToken::find(referee.access_token_id.expect("token"))
        .await?
        .expect("token");
    assert_eq!(token.recipient_email, "redacted");
    app.get(format!("/ref/{raw}"))
        .await
        .assert_inertia()
        .component("references/Closed");
    Ok(())
}
