use app::access::guards::{CandidateContext, OrgContext, require_candidate, resolve_org_user};
use app::api::keys::{self, Owner};
use app::crypto::keys::{self as crypto_keys, NewVault};
use app::crypto::vault::random_bytes;
use app::domain::requests::{self, NewRequest, Recipient};
use app::domain::talent_pool::{self, Snapshot};
use app::domain::tokens::delivery_link_token;
use app::models::{AuditEvent, Membership, OrgRole, Organisation, TalentPoolOptIn, TalentPoolSuggestion, User};
use laravel::db;
use laravel::mail;
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use serde_json::json;

const TOKEN: &str = "bootstrap-token-for-tests-0123456789abcdef";

fn app_with_bootstrap_token() -> Application {
    app::testing::configure().with_env("BOOTSTRAP_TOKEN", TOKEN).create()
}

struct Org {
    owner: User,
    ctx: OrgContext,
    crk: Vec<u8>,
    vault_id: Uuid,
}

async fn org(slug: &str) -> laravel::Result<Org> {
    let owner = create!(User::factory().org() { email: format!("owner@{slug}.test") }).await?;
    let organisation = create!(Organisation { name: slug, slug: slug }).await?;
    let (org_id, user_id) = (organisation.id, owner.id.clone());
    create!(Membership {
        org_id,
        user_id: &user_id,
        role: OrgRole::Owner
    })
    .await?;
    let crk = random_bytes::<32>().to_vec();
    let vault = crypto_keys::insert_vault_key(NewVault::active("organisation", org_id, &crk)).await?;
    let ctx = resolve_org_user(Some(&owner), None).await.expect("org context");
    Ok(Org {
        owner,
        ctx,
        crk,
        vault_id: vault.id,
    })
}

async fn member(org: &Org, email: &str, role: OrgRole) -> laravel::Result<(User, OrgContext)> {
    let user = create!(User::factory().org() { email: email }).await?;
    let (org_id, user_id) = (org.ctx.org_id, user.id.clone());
    create!(Membership {
        org_id,
        user_id: &user_id,
        role
    })
    .await?;
    let ctx = resolve_org_user(Some(&user), None).await.expect("member context");
    Ok((user, ctx))
}

async fn role(ctx: &OrgContext, title: &str, skills: &[&str]) -> laravel::Result<Uuid> {
    requests::create(
        ctx,
        NewRequest {
            title: title.into(),
            skills: skills.iter().map(|s| s.to_string()).collect(),
            location: Some("Canberra ACT".into()),
            field_keys: vec!["resume".into()],
            include_defaults: Some(false),
            ..Default::default()
        },
    )
    .await
}

/// A job seeker with a completed application to the organisation, as a past applicant would be.
async fn applicant(org: &Org, email: &str) -> laravel::Result<(User, CandidateContext)> {
    let seeker = create!(User::factory() { email: email, name: "Jane Citizen" }).await?;
    let ctx = require_candidate(Some(&seeker)).await?;
    let past = role(&org.ctx, "Earlier role", &["Rust"]).await?;
    let account = ctx.candidate_account_id;
    db::query!(
        "INSERT INTO submissions (request_id, candidate_account_id, responder_email, status, submitted_at)
         VALUES ({past}, {account}, {email}, 'received', now())"
    )
    .insert()
    .await?;
    Ok((seeker, ctx))
}

fn snapshot(skills: &[&str]) -> Snapshot {
    Snapshot {
        skills: skills.iter().map(|s| s.to_string()).collect(),
        locations: vec!["Canberra".into()],
        clearance_level: Some("nv1".into()),
        availability: Some("within_a_month".into()),
    }
}

async fn actions() -> laravel::Result<Vec<String>> {
    Ok(AuditEvent::query().get().await?.into_iter().map(|e| e.action).collect())
}

async fn org_key(org: &Org, user: &User, scopes: &[&str]) -> laravel::Result<String> {
    let scopes: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
    Ok(keys::issue(
        Owner::Organisation,
        org.ctx.org_id,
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

fn path_of(url: &str) -> String {
    url.split_once("://")
        .and_then(|(_, rest)| rest.split_once('/'))
        .map(|(_, p)| format!("/{p}"))
        .expect("absolute url")
}

#[laravel::test]
async fn seekers_opt_in_revoke_and_renew_per_organisation(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let (seeker, ctx) = applicant(&acme, "jane@example.com").await?;
    let stranger = create!(User::factory() { email: "stranger@example.com" }).await?;
    let org_id = acme.ctx.org_id.to_string();
    let form = [
        ("org_id", org_id.as_str()),
        ("skills", "Rust, Postgres"),
        ("locations", "Canberra"),
        ("clearance_level", "nv1"),
        ("availability", "immediately"),
    ];

    // Applying never opts anyone in...
    assert_eq!(TalentPoolOptIn::query().count().await?, 0);
    app.post("/talent-pool")
        .acting_as(&stranger)
        .form(form)
        .await
        .assert_status(404);
    app.post("/talent-pool")
        .acting_as(&acme.owner)
        .form(form)
        .await
        .assert_status(403);

    app.post("/talent-pool")
        .acting_as(&seeker)
        .form(form)
        .await
        .assert_redirect();
    let opt_in = TalentPoolOptIn::query().first().await?.expect("opt-in");
    assert_eq!(opt_in.candidate_account_id, ctx.candidate_account_id);
    assert_eq!(opt_in.skills.0, vec!["Rust".to_owned(), "Postgres".to_owned()]);
    let term = opt_in.expires_at.duration_since(opt_in.granted_at).as_hours();
    assert_eq!(term, 365 * 24);

    let listed = talent_pool::list_for_candidate(ctx.candidate_account_id).await?;
    assert_eq!(listed[0]["state"], "active");
    assert_eq!(listed[0]["orgName"], "acme");

    // Another seeker cannot withdraw it...
    app.delete(format!("/talent-pool/{}", opt_in.id))
        .acting_as(&stranger)
        .await
        .assert_status(404);
    app.delete(format!("/talent-pool/{}", opt_in.id))
        .acting_as(&seeker)
        .await
        .assert_redirect();
    let revoked = TalentPoolOptIn::find(opt_in.id).await?.expect("opt-in");
    assert!(revoked.revoked_at.is_some());
    assert_eq!(
        talent_pool::list_for_candidate(ctx.candidate_account_id).await?[0]["state"],
        "revoked"
    );
    // A withdrawn permission is not revived by renewal, only by opting in again...
    app.patch(format!("/talent-pool/{}", opt_in.id))
        .acting_as(&seeker)
        .await
        .assert_status(404);
    app.post("/talent-pool")
        .acting_as(&seeker)
        .form(form)
        .await
        .assert_redirect();
    let again = TalentPoolOptIn::find(opt_in.id).await?.expect("opt-in");
    assert!(again.revoked_at.is_none());

    let actions = actions().await?;
    for action in ["talent_pool.opted_in", "talent_pool.revoked"] {
        assert!(actions.contains(&action.to_owned()), "{action} audited");
    }
    // Audit entries carry IDs only, never the shared values...
    let raw: Vec<String> = db::query!("SELECT coalesce(target_id, '') AS t FROM audit_events")
        .select()
        .await?
        .iter()
        .filter_map(|r| r.try_get("t").ok())
        .collect();
    assert!(raw.iter().all(|t| !t.contains("Rust") && !t.contains("jane@")));

    Ok(())
}

#[laravel::test]
async fn grants_lapse_at_expiry_and_take_their_suggestions(_app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let (_, ctx) = applicant(&acme, "jane@example.com").await?;
    let opt_in = talent_pool::grant(&ctx, acme.ctx.org_id, snapshot(&["Rust", "Postgres"])).await?;
    let open = role(&acme.ctx, "Platform engineer", &["Rust", "Postgres"]).await?;
    assert_eq!(talent_pool::suggestions_for(&acme.ctx, open).await?.len(), 1);

    db::query!("UPDATE talent_pool_opt_ins SET expires_at = now() - interval '1 minute' WHERE id = {opt_in}")
        .update()
        .await?;
    // A lapsed grant is hidden even before the daily job marks it...
    assert!(talent_pool::suggestions_for(&acme.ctx, open).await?.is_empty());

    assert_eq!(talent_pool::expire_lapsed().await?, 1);
    assert_eq!(talent_pool::expire_lapsed().await?, 0);
    let expired = TalentPoolOptIn::find(opt_in).await?.expect("opt-in");
    assert!(expired.expired_at.is_some());
    assert_eq!(TalentPoolSuggestion::query().count().await?, 0);
    assert!(actions().await?.contains(&"talent_pool.expired".to_owned()));
    assert_eq!(
        talent_pool::list_for_candidate(ctx.candidate_account_id).await?[0]["state"],
        "expired"
    );

    // Renewing a lapsed grant restores it for a fresh term...
    talent_pool::renew(opt_in, Some(ctx.candidate_account_id)).await?;
    assert_eq!(talent_pool::suggestions_for(&acme.ctx, open).await?.len(), 1);
    Ok(())
}

#[laravel::test]
async fn only_opted_in_candidates_are_ever_suggested(_app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let (_, opted) = applicant(&acme, "opted@example.com").await?;
    let (_, silent) = applicant(&acme, "silent@example.com").await?;
    // A discoverable profile is not consent to rediscovery...
    db::query!(
        "INSERT INTO discovery_profiles (candidate_account_id, handle, discoverable, skills)
         VALUES ({silent.candidate_account_id}, 'cand_silent', true, '[\"Rust\",\"Postgres\"]')"
    )
    .insert()
    .await?;
    talent_pool::grant(&opted, acme.ctx.org_id, snapshot(&["Rust", "Postgres"])).await?;

    let open = role(&acme.ctx, "Platform engineer", &["Rust", "Postgres"]).await?;
    let suggestions = talent_pool::suggestions_for(&acme.ctx, open).await?;
    assert_eq!(suggestions.len(), 1);
    assert_eq!(
        suggestions[0].matched_skills,
        vec!["Rust".to_owned(), "Postgres".to_owned()]
    );
    assert!(suggestions[0].why.contains("asked to be kept in mind"));

    // A role that doesn't fit the shared skills suggests nobody...
    let other = role(&acme.ctx, "Designer", &["Figma", "Illustrator"]).await?;
    assert!(talent_pool::suggestions_for(&acme.ctx, other).await?.is_empty());

    // Closing a role clears its open suggestions...
    requests::set_status(&acme.ctx, open, "closed").await?;
    assert_eq!(
        TalentPoolSuggestion::query()
            .filter(TalentPoolSuggestion::request_id.eq(open))
            .count()
            .await?,
        0
    );
    Ok(())
}

#[laravel::test]
async fn an_opt_in_to_one_organisation_is_invisible_to_another(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let globex = org("globex").await?;
    let (_, seeker) = applicant(&acme, "jane@example.com").await?;
    talent_pool::grant(&seeker, acme.ctx.org_id, snapshot(&["Rust", "Postgres"])).await?;

    // Not having applied to Globex, the seeker can't opt in there either...
    assert!(
        talent_pool::grant(&seeker, globex.ctx.org_id, snapshot(&["Rust"]))
            .await
            .is_err()
    );

    let acme_role = role(&acme.ctx, "Platform engineer", &["Rust", "Postgres"]).await?;
    let globex_role = role(&globex.ctx, "Platform engineer", &["Rust", "Postgres"]).await?;
    assert_eq!(talent_pool::suggestions_for(&acme.ctx, acme_role).await?.len(), 1);
    assert!(talent_pool::suggestions_for(&globex.ctx, globex_role).await?.is_empty());

    let suggestion = TalentPoolSuggestion::query().first().await?.expect("suggestion");
    assert!(talent_pool::invite(&globex.ctx, suggestion.id).await.is_err());
    assert!(talent_pool::dismiss(&globex.ctx, suggestion.id).await.is_err());
    assert!(talent_pool::suggestions_for(&globex.ctx, acme_role).await.is_err());

    let key = org_key(&globex, &globex.owner, &["match:read"]).await?;
    app.get(format!("/api/v1/requests/{acme_role}/pool-suggestions"))
        .token(&key)
        .await
        .assert_status(404);
    let theirs = app
        .get(format!("/api/v1/requests/{globex_role}/pool-suggestions"))
        .token(&key)
        .await;
    theirs.assert_ok();
    assert_eq!(theirs.json()["suggestions"].as_array().map(Vec::len), Some(0));

    assert_eq!(talent_pool::metrics(&globex.ctx).await?.pool_size, 0);
    assert_eq!(talent_pool::metrics(&acme.ctx).await?.pool_size, 1);
    Ok(())
}

#[laravel::test]
async fn suggestions_carry_only_what_the_candidate_shared(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let (_, seeker) = applicant(&acme, "jane.citizen@example.com").await?;
    db::query!(
        "INSERT INTO discovery_profiles (candidate_account_id, handle, discoverable, clearance_level, skills, location)
         VALUES ({seeker.candidate_account_id}, 'cand_jane', true, 'nv2', '[\"Rust\",\"Kubernetes\"]', 'Hobart')"
    )
    .insert()
    .await?;
    // Shares skills only: no clearance, location or availability...
    talent_pool::grant(
        &seeker,
        acme.ctx.org_id,
        Snapshot {
            skills: vec!["Rust".into(), "Postgres".into()],
            ..Snapshot::default()
        },
    )
    .await?;
    let open = role(&acme.ctx, "Platform engineer", &["Rust", "Postgres"]).await?;

    let key = org_key(&acme, &acme.owner, &["match:read"]).await?;
    let response = app
        .get(format!("/api/v1/requests/{open}/pool-suggestions"))
        .token(&key)
        .await;
    response.assert_ok();
    let body = response.json();
    let suggestion = &body["suggestions"][0];

    let mut keys: Vec<&str> = suggestion
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "availability",
            "clearanceLevel",
            "clearanceMet",
            "clearanceRequired",
            "id",
            "lastAppliedAt",
            "matchedSkills",
            "score",
            "sharedLocations",
            "sharedSkills",
            "why"
        ]
    );
    assert_eq!(suggestion["clearanceLevel"], json!(null));
    assert_eq!(suggestion["sharedLocations"], json!([]));
    assert_eq!(suggestion["sharedSkills"], json!(["Rust", "Postgres"]));

    let text = response.text();
    for unshared in [
        "jane.citizen",
        "Jane Citizen",
        "cand_jane",
        "Hobart",
        "Kubernetes",
        "nv2",
        &seeker.candidate_account_id.to_string(),
        &seeker.user_id,
    ] {
        assert!(!text.contains(unshared), "{unshared} must not be exposed");
    }

    // A stated requirement is shown against what was shared...
    app::domain::clearance::set_requirement(&acme.ctx, open, Some("nv1"), "none").await?;
    let pool = talent_pool::suggestions_for(&acme.ctx, open).await?;
    assert_eq!(pool[0].clearance_required.as_deref(), Some("nv1"));
    assert_eq!(pool[0].clearance_met, Some(false));
    Ok(())
}

#[laravel::test(app = app_with_bootstrap_token)]
async fn recruiters_invite_or_dismiss_and_nobody_is_contacted_automatically(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let owner = create!(User::factory() { email: "owner@acme.test" }).await?;
    let key = app::crypto::vault::generate_customer_key();
    let unlocked = app
        .post("/setup")
        .acting_as(&owner)
        .json(json!({
            "organisationName": "Acme Talent", "bootstrapToken": TOKEN,
            "keyBackupAck": "yes", "keyMode": "import", "encryptionKey": key, "encryptionKeyConfirm": key,
        }))
        .await;
    unlocked.assert_redirect_to("/dashboard");
    let owner = User::find(owner.id.clone()).await?.expect("owner");
    let ctx = resolve_org_user(Some(&owner), None).await.expect("org context");
    let acme = Org {
        owner: owner.clone(),
        ctx: ctx.clone(),
        crk: Vec::new(),
        vault_id: Uuid::nil(),
    };

    let (_, jane) = applicant(&acme, "jane@example.com").await?;
    let (_, sam) = applicant(&acme, "sam@example.com").await?;
    talent_pool::grant(&jane, ctx.org_id, snapshot(&["Rust", "Postgres"])).await?;
    talent_pool::grant(&sam, ctx.org_id, snapshot(&["Rust", "Postgres"])).await?;
    let open = role(&ctx, "Platform engineer", &["Rust", "Postgres"]).await?;
    // Matching contacts nobody...
    mail.assert_nothing_sent();

    app.get(format!("/dashboard/requests/{open}"))
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .component("dashboard/roles/Show")
        .has_count("talentPool.suggestions", 2)
        .equals("talentPool.nudge", true)
        .missing("talentPool.suggestions.0.email");

    let suggestion_for = async |account: Uuid| -> laravel::Result<Uuid> {
        Ok(db::query!(
            "SELECT s.id FROM talent_pool_suggestions s JOIN talent_pool_opt_ins p ON p.id = s.opt_in_id
             WHERE p.candidate_account_id = {account} AND s.request_id = {open}"
        )
        .scalar()
        .await?
        .expect("suggestion"))
    };
    let (jane_suggestion, sam_suggestion) = (
        suggestion_for(jane.candidate_account_id).await?,
        suggestion_for(sam.candidate_account_id).await?,
    );

    app.post(format!("/dashboard/pool-suggestions/{jane_suggestion}/invitations"))
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_redirect();
    mail.assert_sent_where::<app::mail::Email>(|sent| {
        sent.has_to("jane@example.com") && sent.mailable().subject.contains("Platform engineer")
    });
    mail.assert_sent_times::<app::mail::Email>(1);
    let invited = TalentPoolSuggestion::find(jane_suggestion).await?.expect("suggestion");
    assert_eq!(invited.status, "invited");
    let token = invited.access_token_id.expect("linked to the secure link");
    let recipient: Option<String> = db::query!("SELECT recipient_email FROM access_tokens WHERE id = {token}")
        .scalar()
        .await?;
    assert_eq!(recipient.as_deref(), Some("jane@example.com"));

    // A second click on the same suggestion does nothing...
    app.post(format!("/dashboard/pool-suggestions/{jane_suggestion}/invitations"))
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_status(409);

    app.delete(format!("/dashboard/pool-suggestions/{sam_suggestion}"))
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_redirect();
    assert_eq!(
        TalentPoolSuggestion::find(sam_suggestion)
            .await?
            .expect("suggestion")
            .status,
        "dismissed"
    );
    // A refresh does not resurrect a dismissed suggestion...
    talent_pool::refresh_suggestions(open).await?;
    assert!(talent_pool::suggestions_for(&ctx, open).await?.is_empty());

    app.get(format!("/dashboard/requests/{open}"))
        .acting_as(&owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .has_count("talentPool.suggestions", 0)
        .equals("talentPool.nudge", false);

    let actions = actions().await?;
    assert!(actions.contains(&"talent_pool.invited".to_owned()));
    assert!(actions.contains(&"talent_pool.dismissed".to_owned()));
    assert!(actions.contains(&"request.sent".to_owned()));

    let metrics = talent_pool::metrics(&ctx).await?;
    assert_eq!(
        (
            metrics.pool_size,
            metrics.suggestions_shown,
            metrics.invites_sent,
            metrics.invites_applied
        ),
        (2, 2, 1, 0)
    );
    db::query!(
        "INSERT INTO submissions (request_id, candidate_account_id, access_token_id, status, submitted_at)
         VALUES ({open}, {jane.candidate_account_id}, {token}, 'received', now())"
    )
    .insert()
    .await?;
    assert_eq!(talent_pool::metrics(&ctx).await?.invites_applied, 1);
    Ok(())
}

#[laravel::test]
async fn the_recruiter_report_and_api_include_pool_metrics(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let (_, seeker) = applicant(&acme, "jane@example.com").await?;
    talent_pool::grant(&seeker, acme.ctx.org_id, snapshot(&["Rust", "Postgres"])).await?;
    role(&acme.ctx, "Platform engineer", &["Rust", "Postgres"]).await?;

    let key = org_key(&acme, &acme.owner, &["reports:read"]).await?;
    let report = app.get("/api/v1/reports/recruiter").token(&key).await;
    report.assert_ok();
    let body = report.json();
    assert_eq!(body["talentPool"]["poolSize"], 1);
    assert_eq!(body["talentPool"]["invitesSent"], 0);
    assert_eq!(body["summary"]["talentPoolSize"], 1);
    assert!(body["definitions"]["talentPool"].is_string());

    let spec = app.get("/api/v1/openapi.json").await.json();
    assert!(spec["paths"]["/requests/{id}/pool-suggestions"]["get"].is_object());
    assert!(spec["paths"]["/me/talent-pool"]["get"].is_object());
    Ok(())
}

#[laravel::test]
async fn seekers_list_their_own_opt_ins_over_the_api(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let globex = org("globex").await?;
    let (seeker, ctx) = applicant(&acme, "jane@example.com").await?;
    let (_, other) = applicant(&globex, "sam@example.com").await?;
    talent_pool::grant(&ctx, acme.ctx.org_id, snapshot(&["Rust"])).await?;
    talent_pool::grant(&other, globex.ctx.org_id, snapshot(&["Go"])).await?;

    let crk = random_bytes::<32>().to_vec();
    let vault = crypto_keys::insert_vault_key(NewVault::active("candidate", ctx.candidate_account_id, &crk)).await?;
    let issued = keys::issue(
        Owner::Candidate,
        ctx.candidate_account_id,
        &seeker.id,
        "agent",
        &["profile:read".to_owned()],
        30,
        &crk,
        vault.id,
        None,
    )
    .await?;

    let response = app.get("/api/v1/me/talent-pool").token(&issued.key).await;
    response.assert_ok();
    let body = response.json();
    assert_eq!(body["optIns"].as_array().map(Vec::len), Some(1));
    assert_eq!(body["optIns"][0]["orgName"], "acme");
    assert_eq!(body["optIns"][0]["state"], "active");

    // Organisation keys have no candidate scope...
    let org_key = org_key(&acme, &acme.owner, &["roles:read"]).await?;
    app.get("/api/v1/me/talent-pool")
        .token(&org_key)
        .await
        .assert_status(401);
    Ok(())
}

#[laravel::test]
async fn roles_without_create_permission_cannot_see_or_act_on_suggestions(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let (_, seeker) = applicant(&acme, "jane@example.com").await?;
    talent_pool::grant(&seeker, acme.ctx.org_id, snapshot(&["Rust", "Postgres"])).await?;
    let open = role(&acme.ctx, "Platform engineer", &["Rust", "Postgres"]).await?;
    let suggestion = TalentPoolSuggestion::query().first().await?.expect("suggestion");

    let (reviewer_user, reviewer) = member(&acme, "reviewer@acme.test", OrgRole::Reviewer).await?;
    let (_, compliance) = member(&acme, "compliance@acme.test", OrgRole::Compliance).await?;
    for ctx in [&reviewer, &compliance] {
        assert!(talent_pool::suggestions_for(ctx, open).await.is_err());
        assert!(talent_pool::invite(ctx, suggestion.id).await.is_err());
        assert!(talent_pool::dismiss(ctx, suggestion.id).await.is_err());
        assert!(talent_pool::refresh_for(ctx, open).await.is_err());
    }
    // A recruiter only manages the roles they created...
    let (_, recruiter) = member(&acme, "recruiter@acme.test", OrgRole::Recruiter).await?;
    assert!(talent_pool::suggestions_for(&recruiter, open).await.is_err());
    let theirs = role(&recruiter, "Data engineer", &["Rust", "Postgres"]).await?;
    assert_eq!(talent_pool::suggestions_for(&recruiter, theirs).await?.len(), 1);

    app.post(format!("/dashboard/pool-suggestions/{}/invitations", suggestion.id))
        .acting_as(&reviewer_user)
        .await
        .assert_status(403);

    // Keys need the matching scope as well as the role...
    let key = org_key(&acme, &acme.owner, &["roles:read"]).await?;
    app.get(format!("/api/v1/requests/{open}/pool-suggestions"))
        .token(&key)
        .await
        .assert_status(403);
    assert_eq!(
        TalentPoolSuggestion::find(suggestion.id)
            .await?
            .expect("suggestion")
            .status,
        "open"
    );
    Ok(())
}

#[laravel::test]
async fn renewal_reminders_are_sent_once_and_renew_in_one_click(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let acme = org("acme").await?;
    let (_, seeker) = applicant(&acme, "jane@example.com").await?;
    let opt_in = talent_pool::grant(&seeker, acme.ctx.org_id, snapshot(&["Rust"])).await?;

    // Not yet within 14 days...
    assert_eq!(app::jobs::queue_talent_pool_expiry().await?, (0, 0));
    db::query!("UPDATE talent_pool_opt_ins SET expires_at = now() + interval '10 days' WHERE id = {opt_in}")
        .update()
        .await?;

    // The sync test queue runs the reminder job straight away; a second run finds nothing due...
    assert_eq!(app::jobs::queue_talent_pool_expiry().await?, (0, 1));
    assert_eq!(app::jobs::queue_talent_pool_expiry().await?, (0, 0));
    mail.assert_sent_times::<app::mail::Email>(1);
    let link = std::cell::RefCell::new(String::new());
    mail.assert_sent_where::<app::mail::Email>(|sent| {
        *link.borrow_mut() = sent.mailable().cta_url.clone().unwrap_or_default();
        sent.has_to("jane@example.com") && sent.mailable().subject.contains("acme")
    });
    let path = path_of(&link.into_inner());
    assert!(path.starts_with(&format!("/talent-pool/{opt_in}/renew?")));
    assert!(actions().await?.contains(&"talent_pool.reminder_sent".to_owned()));

    // Opening the link only shows the choice...
    app.get(&path)
        .await
        .assert_inertia()
        .component("talent-pool/Renew")
        .equals("orgName", "acme")
        .equals("withdrawn", false);
    let before = TalentPoolOptIn::find(opt_in).await?.expect("opt-in");
    assert!(before.reminder_sent_at.is_some());

    app.post(path.replace(&opt_in.to_string(), &Uuid::nil().to_string()))
        .await
        .assert_status(403);
    app.post(&path).await.assert_redirect();
    let renewed = TalentPoolOptIn::find(opt_in).await?.expect("opt-in");
    assert!(renewed.expires_at > before.expires_at);
    assert!(renewed.reminder_sent_at.is_none());
    assert!(actions().await?.contains(&"talent_pool.renewed".to_owned()));

    // Withdrawn grants get no reminder...
    db::query!(
        "UPDATE talent_pool_opt_ins SET expires_at = now() + interval '5 days', revoked_at = now() WHERE id = {opt_in}"
    )
    .update()
    .await?;
    assert_eq!(app::jobs::queue_talent_pool_expiry().await?, (0, 0));
    app.post(&path).await.assert_status(404);
    Ok(())
}

#[laravel::test]
async fn the_done_page_offers_the_pool_to_a_signed_in_applicant(app: Application) -> laravel::Result<()> {
    let acme = org("acme").await?;
    let (seeker, ctx) = applicant(&acme, "jane@example.com").await?;
    let open = role(&acme.ctx, "Platform engineer", &["Rust"]).await?;
    requests::send(&acme.ctx, open, Recipient::Email("jane@example.com".into()), None).await?;
    let token: Uuid = db::query!("SELECT id FROM access_tokens WHERE request_id = {open}")
        .scalar()
        .await?
        .expect("token");
    let (raw, _) = delivery_link_token(token);

    app.get(format!("/r/{raw}/done"))
        .await
        .assert_inertia()
        .component("links/Done")
        .equals("talentPoolOffer", json!(null));
    app.get(format!("/r/{raw}/done"))
        .acting_as(&seeker)
        .await
        .assert_inertia()
        .equals("talentPoolOffer.orgName", "acme")
        .equals("talentPoolOffer.optedIn", false);

    talent_pool::grant(&ctx, acme.ctx.org_id, snapshot(&["Rust"])).await?;
    app.get(format!("/r/{raw}/done"))
        .acting_as(&seeker)
        .await
        .assert_inertia()
        .equals("talentPoolOffer.optedIn", true);
    Ok(())
}
