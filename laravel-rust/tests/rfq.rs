use app::access::guards::{OrgContext, resolve_org_user};
use app::api::keys::{self as api_keys, Owner};
use app::crypto::keys::{self, NewVault};
use app::crypto::vault::{generate_customer_key, parse_customer_key};
use app::domain::requests::{self, NewRequest};
use app::domain::rfq::{self, RfqDetails, RfqInput};
use app::models::{Membership, OrgRole, Organisation, RfqDetail, RfqPricing, RfqResponse, User};
use laravel::db;
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::json;

struct Org {
    id: Uuid,
    key: String,
    crk: Vec<u8>,
}

async fn org(slug: &str) -> laravel::Result<Org> {
    let org = create!(Organisation { name: slug, slug: slug }).await?;
    let key = generate_customer_key();
    let crk = parse_customer_key(&key).expect("key").to_vec();
    keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;
    Ok(Org { id: org.id, key, crk })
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

async fn unlock(app: &Application, org: &Org, user: &User) -> TestResponse {
    let unlocked = app
        .post("/vault/unlock")
        .acting_as(user)
        .json(json!({ "encryptionKey": org.key }))
        .await;
    unlocked.assert_redirect();
    unlocked
}

async fn ctx(user: &User) -> OrgContext {
    resolve_org_user(Some(user), None).await.expect("org context")
}

fn vault(org: &Org) -> app::access::guards::UnlockedVault {
    app::access::guards::UnlockedVault {
        crk: org.crk.clone(),
        vault_key_id: Uuid::nil(),
        vault_version: 1,
    }
}

async fn rfq_role(recruiter: &User, max: i32) -> laravel::Result<Uuid> {
    let ctx = ctx(recruiter).await;
    let id = requests::create(
        &ctx,
        NewRequest {
            title: "Cleared data analyst".into(),
            field_keys: vec!["resume".into()],
            include_defaults: Some(false),
            ..Default::default()
        },
    )
    .await?;
    let details = RfqDetails::parse(RfqInput {
        is_rfq: true,
        buyer_agency: Some("Department of Defence".into()),
        closes_on: Some("2026-12-09".into()),
        max_candidates: Some(max),
        aps_level: Some("el1".into()),
        clearance: Some("NV1".into()),
        criteria: vec![
            rfq::CriterionInput {
                text: "Demonstrated stakeholder engagement in a complex environment".into(),
                word_limit: Some(5),
                ..Default::default()
            },
            rfq::CriterionInput {
                text: "Experience with Agile delivery".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    })?;
    rfq::save(&ctx, id, details).await?;
    Ok(id)
}

async fn submission(request_id: Uuid, email: &str) -> laravel::Result<Uuid> {
    Ok(db::query!(
        "INSERT INTO submissions (request_id, responder_email, status, submitted_at)
         VALUES ({request_id}, {email}, 'received', now()) RETURNING id"
    )
    .scalar()
    .await?
    .expect("submission"))
}

async fn criteria(request_id: Uuid) -> laravel::Result<Vec<Uuid>> {
    let detail = RfqDetail::find(request_id).await?.expect("rfq");
    Ok(detail.criteria.0.iter().map(|c| c.id).collect())
}

#[laravel::test]
async fn closing_times_are_entered_in_canberra_time_and_stored_in_utc(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let recruiter = member(&acme, "rec@acme.test", OrgRole::Recruiter).await?;
    let unlocked = unlock(&app, &acme, &recruiter).await;

    app.post("/dashboard/requests")
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([
            ("title", "Cleared analyst"),
            ("fields[]", "resume"),
            ("is_rfq", "on"),
            (
                "rfq",
                r#"{"buyerAgency":"Services Australia","closesOn":"2026-12-09","closesTime":"","maxCandidates":2,"apsLevel":"APS6","criteria":[{"text":"Stakeholder engagement","wordLimit":250}]}"#,
            ),
        ])
        .await
        .assert_redirect();

    let detail = RfqDetail::query().first().await?.expect("rfq saved with the role");
    assert_eq!(
        detail.closes_at,
        Some("2026-12-09T12:59:00Z".parse::<Timestamp>()?),
        "a blank time defaults to 11:59pm AEDT"
    );
    assert_eq!(detail.max_candidates, 2);
    assert_eq!(detail.criteria.0[0].word_limit, Some(250));

    // Winter: AEST is UTC+10.
    let winter = rfq::closes_at_from_canberra("2027-06-30", Some("14:00"))?;
    assert_eq!(winter, "2027-06-30T04:00:00Z".parse::<Timestamp>()?);

    app.travel_to("2026-12-07T08:59:00Z".parse::<Timestamp>()?);
    let unlocked = unlock(&app, &acme, &recruiter).await;
    app.get(format!("/dashboard/requests/{}", detail.request_id))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .component("dashboard/roles/Show")
        .equals("rfq.closesOn", "2026-12-09")
        .equals("rfq.closesTime", "23:59")
        .equals("rfq.countdown.label", "Closes in 2d 4h")
        .equals("rfq.countdown.closesLabel", "11:59pm AEDT, 9 Dec")
        .equals("rfq.countdown.urgency", "ok");

    app.travel_to("2026-12-09T01:00:00Z".parse::<Timestamp>()?);
    let unlocked = unlock(&app, &acme, &recruiter).await;
    app.get("/dashboard")
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .equals("openRfqs.0.countdown.urgency", "urgent")
        .equals("openRfqs.0.countdown.urgencyLabel", "Under 24 hours")
        .equals("openRfqs.0.slotsUsed", 0);

    app.travel_to("2026-12-09T13:00:00Z".parse::<Timestamp>()?);
    let unlocked = unlock(&app, &acme, &recruiter).await;
    let after = app
        .get("/dashboard")
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .await;
    after.assert_inertia().equals("openRfqs", json!([]));
    Ok(())
}

#[laravel::test]
async fn the_dashboard_lists_open_rfqs_soonest_first(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let owner = member(&acme, "owner@acme.test", OrgRole::Owner).await?;
    app.travel_to("2026-12-01T00:00:00Z".parse::<Timestamp>()?);
    let unlocked = unlock(&app, &acme, &owner).await;

    let later = rfq_role(&owner, 1).await?;
    let sooner = rfq_role(&owner, 1).await?;
    let c = ctx(&owner).await;
    let mut details = RfqDetails::parse(RfqInput {
        is_rfq: true,
        closes_on: Some("2026-12-04".into()),
        ..Default::default()
    })?;
    details.criteria.clear();
    rfq::save(&c, sooner, details).await?;

    app.get("/dashboard")
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .equals("openRfqs.0.id", sooner.to_string())
        .equals("openRfqs.1.id", later.to_string());
    Ok(())
}

#[laravel::test]
async fn the_seller_cap_blocks_extra_submitted_candidates(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let recruiter = member(&acme, "rec@acme.test", OrgRole::Recruiter).await?;
    let unlocked = unlock(&app, &acme, &recruiter).await;
    let role = rfq_role(&recruiter, 2).await?;
    let (a, b, c) = (
        submission(role, "a@example.com").await?,
        submission(role, "b@example.com").await?,
        submission(role, "c@example.com").await?,
    );

    for id in [a, b] {
        app.patch(format!("/dashboard/submissions/{id}"))
            .acting_as(&recruiter)
            .with_cookies_from(&unlocked)
            .form([("status", "shortlisted")])
            .await
            .assert_redirect();
    }
    app.patch(format!("/dashboard/submissions/{c}"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .header("X-Inertia", "true")
        .header("Referer", "http://localhost:8000/dashboard")
        .form([("status", "interview")])
        .await
        .assert_status(303)
        .assert_session_has(
            "action_error",
            "This RFQ allows 2 candidates per seller and 2 of 2 slots are used. Move another candidate out of the submitted stages first.",
        );
    let status: Option<String> = db::query!("SELECT status FROM submissions WHERE id = {c}")
        .scalar()
        .await?;
    assert_eq!(status.as_deref(), Some("received"));

    // Moving within the submitted stages keeps the same slot.
    app.patch(format!("/dashboard/submissions/{a}"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([("status", "interview")])
        .await
        .assert_redirect();

    app.get(format!("/dashboard/requests/{role}"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .equals("rfq.slotsUsed", 2)
        .equals("rfq.maxCandidates", 2);

    // Freeing a slot lets the next candidate through.
    app.patch(format!("/dashboard/submissions/{b}"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([("status", "declined")])
        .await
        .assert_redirect();
    app.patch(format!("/dashboard/submissions/{c}"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([("status", "shortlisted")])
        .await
        .assert_redirect();
    assert_eq!(rfq::slots_used(role).await?, 2);
    Ok(())
}

#[laravel::test]
async fn responses_need_a_named_sign_off_within_the_word_limit(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let recruiter = member(&acme, "rec@acme.test", OrgRole::Recruiter).await?;
    let unlocked = unlock(&app, &acme, &recruiter).await;
    let role = rfq_role(&recruiter, 1).await?;
    let sub = submission(role, "jane@example.com").await?;
    let [limited, open] = criteria(role).await?[..] else {
        panic!("two criteria")
    };
    let editor = format!("/dashboard/submissions/{sub}/rfq/criteria/{limited}");
    let inertia = |r: laravel::testing::TestRequest| {
        r.header("X-Inertia", "true")
            .header("Referer", "http://localhost:8000/dashboard")
    };

    inertia(
        app.post(format!("{editor}/sign-off"))
            .acting_as(&recruiter)
            .with_cookies_from(&unlocked),
    )
    .form([("signer_name", "Rae Recruiter"), ("confirm", "yes")])
    .await
    .assert_status(303)
    .assert_session_has("action_error", "Save a response before signing it off.");

    app.put(&editor)
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([
            ("body", "Led a  team of\nsix engineers here."),
            ("authorship", "ai_assisted"),
        ])
        .await
        .assert_redirect();
    let saved = RfqResponse::query().first().await?.expect("response");
    assert_eq!((saved.word_count, saved.state.as_str()), (7, "draft"));
    assert_eq!(saved.authorship, "ai_assisted");
    assert!(
        !saved.body_encrypted.contains("engineers"),
        "response text is encrypted at rest"
    );

    inertia(
        app.post(format!("{editor}/sign-off"))
            .acting_as(&recruiter)
            .with_cookies_from(&unlocked),
    )
    .form([("signer_name", "Rae Recruiter"), ("confirm", "yes")])
    .await
    .assert_status(303)
    .assert_session_has("action_error", "This response has 7 words; the limit is 5.");

    app.put(&editor)
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([("body", "Led six engineers."), ("authorship", "ai_assisted")])
        .await
        .assert_redirect();
    app.post(format!("{editor}/sign-off"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([("signer_name", "Rae Recruiter")])
        .await
        .assert_invalid(&["confirm"]);
    app.post(format!("{editor}/sign-off"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([("signer_name", "Rae Recruiter"), ("confirm", "yes")])
        .await
        .assert_redirect();

    let signed = RfqResponse::find(saved.id).await?.expect("response");
    assert_eq!(signed.state, "final");
    assert_eq!(signed.signed_off_name.as_deref(), Some("Rae Recruiter"));
    assert_eq!(signed.signed_off_by.as_deref(), Some(recruiter.id.as_str()));
    let target = saved.id.to_string();
    let audited: Option<i64> = db::query!(
        "SELECT count(*) FROM audit_events WHERE action = 'rfq_response.signed_off' AND target_id = {target}"
    )
    .scalar()
    .await?;
    assert_eq!(audited, Some(1));

    // Editing final text returns it to draft so the pack never carries unsigned changes.
    app.put(&editor)
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([("body", "Led seven engineers."), ("authorship", "human")])
        .await
        .assert_redirect();
    let edited = RfqResponse::find(saved.id).await?.expect("response");
    assert_eq!(edited.state, "draft");
    assert!(edited.signed_off_name.is_none());

    // Unlimited criteria have no ceiling; the workspace shows both.
    app.put(format!("/dashboard/submissions/{sub}/rfq/criteria/{open}"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([("body", "Scrum master for three years."), ("authorship", "human")])
        .await
        .assert_redirect();
    app.get(format!("/dashboard/submissions/{sub}/rfq"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .component("dashboard/rfq/Workspace")
        .equals("criteria.0.response.body", "Led seven engineers.")
        .equals("criteria.0.response.state", "draft")
        .equals("criteria.1.response.wordCount", 5)
        .equals("canEdit", true);
    Ok(())
}

#[laravel::test]
async fn suggestions_come_from_the_candidate_then_the_library(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let recruiter = member(&acme, "rec@acme.test", OrgRole::Recruiter).await?;
    let unlocked = unlock(&app, &acme, &recruiter).await;
    let c = ctx(&recruiter).await;
    let v = vault(&acme);

    let earlier_role = rfq_role(&recruiter, 1).await?;
    let earlier = submission(earlier_role, "jane@example.com").await?;
    let earlier_criterion = criteria(earlier_role).await?[0];
    rfq::save_response(
        &c,
        &v,
        earlier,
        earlier_criterion,
        "Ran stakeholder forums.",
        rfq::Authorship::Human,
    )
    .await?;

    app.post("/dashboard/rfq-answers")
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([
            ("title", "Engagement at Home Affairs"),
            ("tags", "Stakeholder engagement, cloud"),
            ("body", "Our consultants brief senior executives weekly."),
        ])
        .await
        .assert_redirect();
    app.post("/dashboard/rfq-answers")
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([("title", "Unrelated"), ("tags", "payroll"), ("body", "Payroll text.")])
        .await
        .assert_redirect();

    let role = rfq_role(&recruiter, 1).await?;
    let sub = submission(role, "JANE@example.com").await?;
    let page = app
        .get(format!("/dashboard/submissions/{sub}/rfq"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .await;
    page.assert_inertia()
        .equals("criteria.0.suggestions.0.source", "candidate")
        .equals("criteria.0.suggestions.0.body", "Ran stakeholder forums.")
        .equals("criteria.0.suggestions.1.source", "library")
        .equals("criteria.0.suggestions.1.title", "Engagement at Home Affairs")
        .missing("criteria.0.suggestions.2")
        .equals("criteria.0.response", serde_json::Value::Null);
    assert_eq!(
        RfqResponse::query()
            .filter(RfqResponse::submission_id.eq(sub))
            .count()
            .await?,
        0
    );
    Ok(())
}

#[laravel::test]
async fn pricing_is_stored_in_cents_and_shared_with_the_candidate(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let recruiter = member(&acme, "rec@acme.test", OrgRole::Recruiter).await?;
    let unlocked = unlock(&app, &acme, &recruiter).await;
    let role = rfq_role(&recruiter, 1).await?;

    let seeker = create!(User::factory() { email: "jane@example.com" }).await?;
    let seeker_key = generate_customer_key();
    let enrolled = app
        .post("/vault/enroll")
        .acting_as(&seeker)
        .json(json!({ "keyBackupAck": "yes", "keyMode": "import", "encryptionKey": seeker_key, "encryptionKeyConfirm": seeker_key }))
        .await;
    enrolled.assert_redirect();
    let account: Uuid = db::query!("SELECT id FROM candidate_accounts WHERE user_id = {seeker.id}")
        .scalar()
        .await?
        .expect("account");
    let sub = submission(role, "jane@example.com").await?;
    db::query!("UPDATE submissions SET candidate_account_id = {account} WHERE id = {sub}")
        .update()
        .await?;

    app.put(format!("/dashboard/submissions/{sub}/rfq/pricing"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([
            ("pay_rate", "85.50"),
            ("rate_unit", "hour"),
            ("margin_kind", "percent"),
            ("margin_value", "12.5"),
            ("gst_note", "Rates exclude GST."),
            ("engagement_end", "2027-06-30"),
        ])
        .await
        .assert_redirect();
    let pricing = RfqPricing::find(sub).await?.expect("pricing");
    assert_eq!(pricing.pay_rate_cents, 8_550);
    assert_eq!(pricing.margin_value, 1_250);
    assert_eq!(pricing.charge_rate_cents, 9_619);
    assert_eq!(
        pricing.engagement_end.map(|d| d.to_string()).as_deref(),
        Some("2027-06-30")
    );

    app.put(format!("/dashboard/submissions/{sub}/rfq/pricing"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .form([("pay_rate", "90"), ("margin_kind", "amount"), ("margin_value", "12.00")])
        .await
        .assert_redirect();
    let pricing = RfqPricing::find(sub).await?.expect("pricing");
    assert_eq!((pricing.pay_rate_cents, pricing.charge_rate_cents), (9_000, 10_200));

    let terms = || async { app.get("/roles").acting_as(&seeker).with_cookies_from(&enrolled).await };
    terms()
        .await
        .assert_inertia()
        .component("seeker/Roles")
        .equals("roles.0.response.pricing", serde_json::Value::Null);

    app.post(format!("/dashboard/submissions/{sub}/rfq/pricing/share"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .await
        .assert_redirect();
    terms()
        .await
        .assert_inertia()
        .equals("roles.0.response.pricing.payRateCents", 9_000)
        .equals("roles.0.response.pricing.marginCents", 1_200)
        .equals("roles.0.response.pricing.chargeRateCents", 10_200);

    app.delete(format!("/dashboard/submissions/{sub}/rfq/pricing/share"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .await
        .assert_redirect();
    terms()
        .await
        .assert_inertia()
        .equals("roles.0.response.pricing", serde_json::Value::Null);

    let actions: Vec<String> =
        db::query!("SELECT action FROM audit_events WHERE action LIKE 'rfq_pricing.%' ORDER BY seq")
            .select()
            .await?
            .iter()
            .map(|r| r.try_get("action"))
            .collect::<laravel::Result<_>>()?;
    assert_eq!(
        actions,
        [
            "rfq_pricing.updated",
            "rfq_pricing.updated",
            "rfq_pricing.shared",
            "rfq_pricing.unshared"
        ]
    );
    Ok(())
}

#[laravel::test]
async fn the_response_pack_prints_signed_off_candidates_up_to_the_cap(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let recruiter = member(&acme, "rec@acme.test", OrgRole::Recruiter).await?;
    let unlocked = unlock(&app, &acme, &recruiter).await;
    let (c, v) = (ctx(&recruiter).await, vault(&acme));
    let role = rfq_role(&recruiter, 1).await?;
    let [first, second] = criteria(role).await?[..] else {
        panic!("two criteria")
    };
    let sub = submission(role, "jane@example.com").await?;
    let waiting = submission(role, "other@example.com").await?;
    requests::set_submission_status(&c, sub, "shortlisted", false).await?;
    rfq::save_response(&c, &v, sub, first, "Ran <b>forums</b>.", rfq::Authorship::Human).await?;
    rfq::sign_off(&c, sub, first, "Rae Recruiter").await?;
    rfq::save_response(&c, &v, sub, second, "Unsigned draft text.", rfq::Authorship::AiAssisted).await?;
    rfq::save_pricing(
        &c,
        sub,
        rfq::PricingInput {
            pay_rate: "100".into(),
            margin_kind: "amount".into(),
            margin_value: "15".into(),
            ..Default::default()
        },
    )
    .await?;

    let pack = app
        .get(format!("/dashboard/requests/{role}/rfq-pack"))
        .acting_as(&recruiter)
        .with_cookies_from(&unlocked)
        .await;
    pack.assert_ok().assert_header("cache-control", "private, no-store");
    let html = pack.text();
    assert!(
        html.contains("Ran &lt;b&gt;forums&lt;/b&gt;."),
        "candidate text is escaped"
    );
    assert!(html.contains("signed off by Rae Recruiter"));
    assert!(!html.contains("Unsigned draft text."));
    assert!(html.contains("$115.00 per hour"));
    assert!(html.contains("11:59pm AEDT, 9 Dec"));
    assert!(html.contains("jane@example.com"));
    assert!(!html.contains("other@example.com"));
    let _ = waiting;
    let audited: Option<i64> = db::query!("SELECT count(*) FROM audit_events WHERE action = 'export.rfq_pack'")
        .scalar()
        .await?;
    assert_eq!(audited, Some(1));
    Ok(())
}

#[laravel::test]
async fn reviewers_and_other_recruiters_cannot_edit_responses(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let owner_recruiter = member(&acme, "rec@acme.test", OrgRole::Recruiter).await?;
    let other_recruiter = member(&acme, "other@acme.test", OrgRole::Recruiter).await?;
    let reviewer = member(&acme, "rev@acme.test", OrgRole::Reviewer).await?;
    let role = rfq_role(&owner_recruiter, 1).await?;
    let sub = submission(role, "jane@example.com").await?;
    let criterion = criteria(role).await?[0];
    let c = ctx(&owner_recruiter).await;
    requests::share_submission(&c, sub, &reviewer.id).await?;

    let reviewer_session = unlock(&app, &acme, &reviewer).await;
    app.get(format!("/dashboard/submissions/{sub}/rfq"))
        .acting_as(&reviewer)
        .with_cookies_from(&reviewer_session)
        .await
        .assert_inertia()
        .equals("canEdit", false);
    app.put(format!("/dashboard/submissions/{sub}/rfq/criteria/{criterion}"))
        .acting_as(&reviewer)
        .with_cookies_from(&reviewer_session)
        .form([("body", "Reviewer text"), ("authorship", "human")])
        .await
        .assert_forbidden();
    app.put(format!("/dashboard/submissions/{sub}/rfq/pricing"))
        .acting_as(&reviewer)
        .with_cookies_from(&reviewer_session)
        .form([("pay_rate", "1"), ("margin_kind", "amount"), ("margin_value", "1")])
        .await
        .assert_forbidden();
    app.put(format!("/dashboard/requests/{role}/rfq"))
        .acting_as(&reviewer)
        .with_cookies_from(&reviewer_session)
        .form([("rfq", "{}")])
        .await
        .assert_forbidden();
    app.get("/dashboard/rfq-answers")
        .acting_as(&reviewer)
        .with_cookies_from(&reviewer_session)
        .await
        .assert_forbidden();

    let other_session = unlock(&app, &acme, &other_recruiter).await;
    app.get(format!("/dashboard/submissions/{sub}/rfq"))
        .acting_as(&other_recruiter)
        .with_cookies_from(&other_session)
        .await
        .assert_not_found();
    app.put(format!("/dashboard/requests/{role}/rfq"))
        .acting_as(&other_recruiter)
        .with_cookies_from(&other_session)
        .form([("rfq", "{}")])
        .await
        .assert_not_found();
    assert!(RfqResponse::query().first().await?.is_none());
    Ok(())
}

#[laravel::test]
async fn tenants_never_see_each_others_rfqs(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let globex = org("globex").await?;
    let acme_owner = member(&acme, "owner@acme.test", OrgRole::Owner).await?;
    let globex_owner = member(&globex, "owner@globex.test", OrgRole::Owner).await?;
    let role = rfq_role(&acme_owner, 1).await?;
    let sub = submission(role, "jane@example.com").await?;
    let criterion = criteria(role).await?[0];
    let (c, v) = (ctx(&acme_owner).await, vault(&acme));
    rfq::save_answer(&c, &v, "Acme secret", "stakeholder engagement", "Acme answer text.").await?;

    let session = unlock(&app, &globex, &globex_owner).await;
    for path in [
        format!("/dashboard/submissions/{sub}/rfq"),
        format!("/dashboard/requests/{role}/rfq-pack"),
    ] {
        app.get(path)
            .acting_as(&globex_owner)
            .with_cookies_from(&session)
            .await
            .assert_not_found();
    }
    app.put(format!("/dashboard/submissions/{sub}/rfq/criteria/{criterion}"))
        .acting_as(&globex_owner)
        .with_cookies_from(&session)
        .form([("body", "x"), ("authorship", "human")])
        .await
        .assert_not_found();
    app.put(format!("/dashboard/requests/{role}/rfq"))
        .acting_as(&globex_owner)
        .with_cookies_from(&session)
        .form([("rfq", "{}")])
        .await
        .assert_not_found();
    app.get("/dashboard")
        .acting_as(&globex_owner)
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .equals("openRfqs", json!([]));
    app.get("/dashboard/rfq-answers")
        .acting_as(&globex_owner)
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .equals("answers", json!([]));
    let answer: Uuid = db::query!("SELECT id FROM rfq_answers LIMIT 1")
        .scalar()
        .await?
        .expect("answer");
    app.delete(format!("/dashboard/rfq-answers/{answer}"))
        .acting_as(&globex_owner)
        .with_cookies_from(&session)
        .await
        .assert_not_found();
    Ok(())
}

async fn api_key(org: &Org, user: &User, scopes: &[&str]) -> laravel::Result<String> {
    let vault = keys::active_vault("organisation", org.id).await?.expect("vault");
    let scopes: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
    Ok(api_keys::issue(
        Owner::Organisation,
        org.id,
        &user.id,
        "agent",
        &scopes,
        30,
        &org.crk,
        vault.id,
        None,
    )
    .await?
    .key)
}

#[laravel::test]
async fn the_api_reads_and_writes_rfqs_and_pricing(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let globex = org("globex").await?;
    let owner = member(&acme, "owner@acme.test", OrgRole::Owner).await?;
    let outsider = member(&globex, "owner@globex.test", OrgRole::Owner).await?;
    let key = api_key(
        &acme,
        &owner,
        &["roles:read", "roles:write", "submissions:read", "submissions:write"],
    )
    .await?;
    let read_only = api_key(&acme, &owner, &["roles:read"]).await?;
    let foreign = api_key(&globex, &outsider, &["roles:read", "submissions:read"]).await?;

    let created = app
        .post("/api/v1/requests")
        .token(&key)
        .json(json!({ "title": "Cloud engineer" }))
        .await;
    let role = created.json()["id"].as_str().expect("id").to_owned();
    app.get(format!("/api/v1/requests/{role}/rfq"))
        .token(&key)
        .await
        .assert_status(404);

    let saved = app
        .put(format!("/api/v1/requests/{role}/rfq"))
        .token(&key)
        .json(json!({
            "buyerAgency": "ATO", "closesOn": "2026-12-09", "maxCandidates": 3, "apsLevel": "APS6",
            "criteria": [{ "text": "Cloud migration", "wordLimit": 300 }],
        }))
        .await;
    saved.assert_ok();
    assert_eq!(saved.json()["rfq"]["closesAt"], "2026-12-09T12:59:00Z");
    assert_eq!(saved.json()["rfq"]["maxCandidates"], 3);
    app.put(format!("/api/v1/requests/{role}/rfq"))
        .token(&key)
        .json(json!({ "maxCandidates": 0 }))
        .await
        .assert_status(422);
    app.put(format!("/api/v1/requests/{role}/rfq"))
        .token(&read_only)
        .json(json!({}))
        .await
        .assert_status(403);
    app.get(format!("/api/v1/requests/{role}/rfq"))
        .token(&foreign)
        .await
        .assert_status(404);

    let role: Uuid = role.parse().expect("uuid");
    let sub = submission(role, "jane@example.com").await?;
    let priced = app
        .put(format!("/api/v1/submissions/{sub}/pricing"))
        .token(&key)
        .json(json!({ "payRate": "100.00", "marginKind": "percent", "marginValue": 10, "sharedWithCandidate": true }))
        .await;
    priced.assert_ok();
    assert_eq!(priced.json()["pricing"]["chargeRateCents"], 11_000);
    assert!(priced.json()["pricing"]["sharedWithCandidateAt"].is_string());
    app.get(format!("/api/v1/submissions/{sub}/pricing"))
        .token(&key)
        .await
        .assert_ok()
        .assert_json_path("pricing.payRateCents", 10_000);
    app.get(format!("/api/v1/submissions/{sub}/pricing"))
        .token(&foreign)
        .await
        .assert_status(404);

    let spec = app.get("/api/v1/openapi.json").await;
    assert!(spec.json()["paths"]["/requests/{id}/rfq"]["put"]["requestBody"].is_object());
    assert!(spec.json()["paths"]["/submissions/{id}/pricing"]["get"].is_object());
    Ok(())
}

#[laravel::test]
async fn purging_an_application_shreds_its_rfq_responses(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let acme = org("acme").await?;
    let owner = member(&acme, "owner@acme.test", OrgRole::Owner).await?;
    let (c, v) = (ctx(&owner).await, vault(&acme));
    let role = rfq_role(&owner, 1).await?;
    let sub = submission(role, "jane@example.com").await?;
    rfq::save_response(&c, &v, sub, criteria(role).await?[0], "Text.", rfq::Authorship::Human).await?;
    let dek = RfqResponse::query().first().await?.expect("response").dek_id;

    app::domain::retention::purge_submission(sub, app::models::ActorType::OrgUser, Some(&owner.id)).await?;

    assert!(RfqResponse::query().first().await?.is_none());
    let shredded: Option<bool> = db::query!("SELECT wrapped_key IS NULL FROM data_keys WHERE id = {dek}")
        .scalar()
        .await?;
    assert_eq!(shredded, Some(true));
    Ok(())
}
