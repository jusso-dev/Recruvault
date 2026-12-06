use app::access::guards::resolve_org_user;
use app::crypto::keys::{self, NewVault};
use app::crypto::vault::{generate_customer_key, parse_customer_key};
use app::domain::requests::{self, NewRequest, Recipient};
use app::domain::responses::{self, Response};
use app::domain::signals::{self, Identity, PrintKind};
use app::jobs::ComputeSubmissionSignals;
use app::models::{
    AccessToken, ActorType, CandidateAccount, Membership, OrgRole, Organisation, SignalKind, SignalSeverity,
    SignalStatus, SubmissionSignal, User,
};
use laravel::db;
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use serde_json::json;
use std::collections::HashMap;

struct Org {
    id: Uuid,
    owner: User,
    key: String,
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
    let key = generate_customer_key();
    let crk = parse_customer_key(&key).expect("key").to_vec();
    keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;
    Ok(Org { id: org.id, owner, key })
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

async fn unlock(app: &Application, user: &User, key: &str) -> laravel::testing::TestResponse {
    let unlocked = app
        .post("/vault/unlock")
        .acting_as(user)
        .json(json!({ "encryptionKey": key }))
        .await;
    unlocked.assert_redirect();
    unlocked
}

async fn role(org: &Org, fields: &[&str]) -> laravel::Result<Uuid> {
    let ctx = resolve_org_user(Some(&org.owner), None).await.expect("ctx");
    requests::create(
        &ctx,
        NewRequest {
            title: "Cleared analyst".into(),
            field_keys: fields.iter().map(|f| f.to_string()).collect(),
            include_defaults: Some(false),
            ..Default::default()
        },
    )
    .await
}

/// Sends a link and submits through the real response path; the signals job runs on the sync queue.
async fn apply(
    org: &Org,
    request_id: Uuid,
    email: &str,
    phone: Option<&str>,
    candidate: Option<Uuid>,
    clearance: Option<&str>,
) -> laravel::Result<Uuid> {
    let ctx = resolve_org_user(Some(&org.owner), None).await.expect("ctx");
    requests::send(&ctx, request_id, Recipient::Email(email.into()), phone).await?;
    let token = AccessToken::query()
        .filter(AccessToken::request_id.eq(request_id) & AccessToken::recipient_email.eq(email.to_lowercase()))
        .first()
        .await?
        .expect("token");
    let mut answers = HashMap::new();
    let fields = db::query!("SELECT id, key FROM request_fields WHERE request_id = {request_id}")
        .select()
        .await?;
    for field in fields {
        let value = match field.try_get::<String>("key")?.as_str() {
            "clearance_level" => match clearance {
                Some(level) => level.to_string(),
                None => continue,
            },
            _ => "CL-12345".to_string(),
        };
        answers.insert(field.try_get::<Uuid>("id")?, value);
    }
    responses::submit(
        &token,
        candidate,
        Response {
            answers,
            files: HashMap::new(),
            consent: true,
            nda: false,
            nda_document_id: None,
            wallet_items_used: Vec::new(),
            representation: None,
        },
    )
    .await
}

async fn candidate(email: &str, phone: Option<&str>) -> laravel::Result<Uuid> {
    let user = create!(User::factory() { email: email }).await?;
    let user_id = user.id.clone();
    Ok(create!(CandidateAccount {
        user_id: &user_id,
        phone: phone.map(str::to_owned)
    })
    .await?
    .id)
}

async fn signals_on(submission_id: Uuid) -> laravel::Result<Vec<SubmissionSignal>> {
    SubmissionSignal::query()
        .filter(SubmissionSignal::submission_id.eq(submission_id))
        .get()
        .await
}

fn kinds(signals: &[SubmissionSignal]) -> Vec<SignalKind> {
    signals.iter().map(|s| s.kind).collect()
}

// --- Must-have triage ---------------------------------------------------------------------

#[laravel::test]
async fn recruiters_filter_by_minimum_clearance_without_hiding_anyone(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme").await?;
    let request_id = role(&acme, &["clearance_level"]).await?;
    let nv2 = apply(&acme, request_id, "nv2@example.com", None, None, Some("nv2")).await?;
    let baseline = apply(&acme, request_id, "baseline@example.com", None, None, Some("baseline")).await?;
    let unlocked = unlock(&app, &acme.owner, &acme.key).await;

    app.put(format!("/dashboard/requests/{request_id}/must-haves"))
        .acting_as(&acme.owner)
        .with_cookies_from(&unlocked)
        .form([("min_clearance", "nv1")])
        .await
        .assert_redirect();
    app.assert_database_has(
        "role_must_haves",
        json!({ "request_id": request_id, "kind": "min_clearance", "value": "nv1" }),
    )
    .await;

    let page = |filter: &'static str| {
        let path = match filter {
            "all" => format!("/dashboard/requests/{request_id}"),
            f => format!("/dashboard/requests/{request_id}?triage={f}"),
        };
        app.get(path).acting_as(&acme.owner).with_cookies_from(&unlocked)
    };

    page("meets")
        .await
        .assert_inertia()
        .component("dashboard/roles/Show")
        .equals("triageFilter", "meets")
        .has_count("submissions", 1)
        .equals("submissions.0.id", json!(nv2))
        .equals("submissions.0.triage.status", "meets")
        .equals("triageCounts", json!({ "all": 2, "meets": 1, "missing": 1 }));

    page("missing")
        .await
        .assert_inertia()
        .has_count("submissions", 1)
        .equals("submissions.0.id", json!(baseline))
        .equals(
            "submissions.0.triage.criteria.0.reason",
            "Declared Baseline; the role needs Negative Vetting 1 (NV1) or higher.",
        );

    page("all").await.assert_inertia().has_count("submissions", 2);

    // Nothing was rejected: both applications keep their stage...
    let statuses: Vec<String> = db::query!("SELECT status FROM submissions WHERE request_id = {request_id}")
        .select()
        .await?
        .iter()
        .filter_map(|r| r.try_get("status").ok())
        .collect();
    assert!(statuses.iter().all(|s| s == "received"));

    app.put(format!("/dashboard/requests/{request_id}/must-haves"))
        .acting_as(&acme.owner)
        .with_cookies_from(&unlocked)
        .form([("min_clearance", "")])
        .await
        .assert_redirect();
    app.assert_database_missing("role_must_haves", json!({ "request_id": request_id }))
        .await;
    drop(mail);
    Ok(())
}

#[laravel::test]
async fn must_haves_need_a_clearance_question_and_a_known_level(app: Application) -> laravel::Result<()> {
    let acme = org("acme-mh").await?;
    let no_clearance = role(&acme, &["clearance_id"]).await?;
    let with_clearance = role(&acme, &["clearance_level"]).await?;
    let unlocked = unlock(&app, &acme.owner, &acme.key).await;
    let ctx = resolve_org_user(Some(&acme.owner), None).await.expect("ctx");

    let refused = app::domain::triage::set_min_clearance(&ctx, no_clearance, Some("nv1")).await;
    assert_eq!(refused.map_err(|e| e.status().as_u16()).err(), Some(422));
    let unknown = app::domain::triage::set_min_clearance(&ctx, with_clearance, Some("ultra")).await;
    assert_eq!(unknown.map_err(|e| e.status().as_u16()).err(), Some(422));

    app.put(format!("/dashboard/requests/{with_clearance}/must-haves"))
        .acting_as(&acme.owner)
        .with_cookies_from(&unlocked)
        .form([("min_clearance", "nv2")])
        .await
        .assert_redirect();
    let target = with_clearance.to_string();
    let actions: Vec<String> = db::query!("SELECT action FROM audit_events WHERE target_id = {target}")
        .select()
        .await?
        .iter()
        .filter_map(|r| r.try_get("action").ok())
        .collect();
    assert!(actions.contains(&"request.must_haves.updated".to_string()));
    Ok(())
}

#[laravel::test]
async fn reviewers_and_other_tenants_cannot_set_must_haves(app: Application) -> laravel::Result<()> {
    let acme = org("acme-rb").await?;
    let globex = org("globex-rb").await?;
    let request_id = role(&acme, &["clearance_level"]).await?;
    let reviewer = member(&acme, "reviewer@acme-rb.test", OrgRole::Reviewer).await?;

    app.put(format!("/dashboard/requests/{request_id}/must-haves"))
        .acting_as(&reviewer)
        .form([("min_clearance", "nv1")])
        .await
        .assert_forbidden();

    let outsider = unlock(&app, &globex.owner, &globex.key).await;
    app.put(format!("/dashboard/requests/{request_id}/must-haves"))
        .acting_as(&globex.owner)
        .with_cookies_from(&outsider)
        .form([("min_clearance", "nv1")])
        .await
        .assert_not_found();
    app.assert_database_missing("role_must_haves", json!({ "request_id": request_id }))
        .await;
    Ok(())
}

// --- Signals ------------------------------------------------------------------------------

#[laravel::test]
async fn a_phone_reused_by_different_applicants_is_flagged_on_both(_app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-ph").await?;
    let request_id = role(&acme, &["clearance_id"]).await?;
    let first = apply(&acme, request_id, "ann@example.com", Some("+61400111222"), None, None).await?;
    let second = apply(&acme, request_id, "bob@example.com", Some("0400 111 222"), None, None).await?;
    let third = apply(&acme, request_id, "cat@example.com", Some("+61400999888"), None, None).await?;

    let on_second = signals_on(second).await?;
    assert_eq!(kinds(&on_second), vec![SignalKind::SharedPhone]);
    assert_eq!(on_second[0].severity, SignalSeverity::Warn);
    assert_eq!(on_second[0].related_submission_ids.0, vec![first]);
    assert!(on_second[0].explanation.contains("worth confirming"));
    assert_eq!(kinds(&signals_on(first).await?), vec![SignalKind::SharedPhone]);
    assert!(signals_on(third).await?.is_empty());

    // Only keyed digests are stored, never the number...
    let stored: Vec<String> = db::query!("SELECT digest FROM submission_fingerprints WHERE submission_id = {second}")
        .select()
        .await?
        .iter()
        .filter_map(|r| r.try_get("digest").ok())
        .collect();
    assert!(stored.iter().all(|d| d.len() == 64 && !d.contains("400111222")));
    drop(mail);
    Ok(())
}

#[laravel::test]
async fn the_same_person_applying_twice_is_not_flagged(_app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-same").await?;
    let first_role = role(&acme, &["clearance_id"]).await?;
    let second_role = role(&acme, &["clearance_id"]).await?;
    let one = apply(&acme, first_role, "dee@example.com", Some("+61400111333"), None, None).await?;
    let two = apply(&acme, second_role, "dee@example.com", Some("+61400111333"), None, None).await?;
    assert!(signals_on(one).await?.is_empty());
    assert!(signals_on(two).await?.is_empty());
    drop(mail);
    Ok(())
}

#[laravel::test]
async fn one_email_across_two_job_seeker_accounts_is_flagged(_app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-em").await?;
    let request_id = role(&acme, &["clearance_id"]).await?;
    let first_account = candidate("eve@example.com", None).await?;
    let second_account = candidate("eve.other@example.com", None).await?;

    let first = apply(&acme, request_id, "eve@example.com", None, Some(first_account), None).await?;
    // A second account applying from a link sent to the first account's address...
    let second = apply(&acme, request_id, "Eve+2@Example.com", None, Some(second_account), None).await?;

    let on_second = kinds(&signals_on(second).await?);
    assert!(on_second.contains(&SignalKind::SharedEmail));
    assert!(on_second.contains(&SignalKind::AccountEmailMismatch));
    assert!(kinds(&signals_on(first).await?).contains(&SignalKind::SharedEmail));
    assert!(!kinds(&signals_on(first).await?).contains(&SignalKind::AccountEmailMismatch));
    drop(mail);
    Ok(())
}

#[laravel::test]
async fn an_account_matching_its_link_address_is_not_flagged(_app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-ok").await?;
    let request_id = role(&acme, &["clearance_id"]).await?;
    let account = candidate("fay@example.com", None).await?;
    let submission = apply(&acme, request_id, "fay@example.com", None, Some(account), None).await?;
    assert!(signals_on(submission).await?.is_empty());
    drop(mail);
    Ok(())
}

#[laravel::test]
async fn an_identical_resume_from_different_applicants_is_flagged(_app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-cv").await?;
    let request_id = role(&acme, &["clearance_id"]).await?;
    let first = apply(&acme, request_id, "gus@example.com", None, None, None).await?;
    let second = apply(&acme, request_id, "hal@example.com", None, None, None).await?;
    let third = apply(&acme, request_id, "ivy@example.com", None, None, None).await?;

    // Object storage isn't reachable in tests, so the resume bytes are fingerprinted directly as
    // the submit path does...
    let resume = b"%PDF-1.7 the very same resume".as_slice();
    for (submission, email, bytes) in [
        (first, "gus@example.com", resume),
        (second, "hal@example.com", resume),
        (third, "ivy@example.com", b"%PDF-1.7 a different resume".as_slice()),
    ] {
        let prints = signals::fingerprints(
            acme.id,
            Identity {
                link_email: email,
                resume: Some(bytes),
                ..Default::default()
            },
        )
        .await?;
        signals::store_fingerprints(submission, acme.id, &prints).await?;
    }
    signals::compute(first).await?;
    signals::compute(second).await?;
    signals::compute(third).await?;

    assert_eq!(kinds(&signals_on(second).await?), vec![SignalKind::DuplicateResume]);
    assert_eq!(signals_on(first).await?[0].related_submission_ids.0, vec![second]);
    assert!(signals_on(third).await?.is_empty());
    drop(mail);
    Ok(())
}

#[laravel::test]
async fn several_applicants_from_one_network_are_flagged_for_information(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-ip").await?;
    let request_id = role(&acme, &["clearance_id"]).await?;
    let ids = [
        apply(&acme, request_id, "j1@example.com", None, None, None).await?,
        apply(&acme, request_id, "j2@example.com", None, None, None).await?,
        apply(&acme, request_id, "j3@example.com", None, None, None).await?,
    ];
    let lone = apply(&acme, request_id, "j4@example.com", None, None, None).await?;
    for id in ids {
        db::query!("UPDATE consents SET ip = '203.0.113.7' WHERE submission_id = {id}")
            .update()
            .await?;
    }
    db::query!("UPDATE consents SET ip = '198.51.100.1' WHERE submission_id = {lone}")
        .update()
        .await?;

    app.job(ComputeSubmissionSignals { submission_id: ids[2] })
        .await
        .assert_succeeded();

    for id in ids {
        let found = signals_on(id).await?;
        assert_eq!(kinds(&found), vec![SignalKind::SameNetworkBurst], "{id}");
        assert_eq!(found[0].severity, SignalSeverity::Info);
        assert_eq!(found[0].related_submission_ids.0.len(), 2);
    }
    assert!(signals_on(lone).await?.is_empty());
    drop(mail);
    Ok(())
}

#[laravel::test]
async fn two_applicants_from_one_network_are_not_a_burst(_app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-ip2").await?;
    let request_id = role(&acme, &["clearance_id"]).await?;
    let one = apply(&acme, request_id, "k1@example.com", None, None, None).await?;
    let two = apply(&acme, request_id, "k2@example.com", None, None, None).await?;
    db::query!("UPDATE consents SET ip = '203.0.113.9' WHERE submission_id IN ({one}, {two})")
        .update()
        .await?;
    signals::compute(two).await?;
    assert!(signals_on(two).await?.is_empty());
    drop(mail);
    Ok(())
}

#[laravel::test]
async fn fingerprints_never_match_across_organisations(_app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-x").await?;
    let globex = org("globex-x").await?;
    for kind in [PrintKind::LinkEmail, PrintKind::Phone, PrintKind::Resume] {
        assert_ne!(
            signals::fingerprint(acme.id, kind, b"same value")?,
            signals::fingerprint(globex.id, kind, b"same value")?
        );
    }
    assert_eq!(
        signals::fingerprint(acme.id, PrintKind::LinkEmail, b"a@b.c")?,
        signals::fingerprint(acme.id, PrintKind::AccountEmail, b"a@b.c")?
    );

    let acme_role = role(&acme, &["clearance_id"]).await?;
    let globex_role = role(&globex, &["clearance_id"]).await?;
    let mine = apply(&acme, acme_role, "lou@example.com", Some("+61400555666"), None, None).await?;
    let theirs = apply(
        &globex,
        globex_role,
        "max@example.com",
        Some("+61400555666"),
        None,
        None,
    )
    .await?;
    assert!(signals_on(mine).await?.is_empty());
    assert!(signals_on(theirs).await?.is_empty());
    drop(mail);
    Ok(())
}

#[laravel::test]
async fn purging_an_application_removes_its_fingerprints(_app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-purge").await?;
    let request_id = role(&acme, &["clearance_id"]).await?;
    let gone = apply(&acme, request_id, "ned@example.com", Some("+61400777888"), None, None).await?;
    let flagged = apply(&acme, request_id, "nia@example.com", Some("+61400777888"), None, None).await?;
    let signal = signals_on(gone).await?.remove(0).id;
    db::query!("UPDATE submission_signals SET status = 'dismissed', review_note = 'Spoke to Ned' WHERE id = {signal}")
        .update()
        .await?;
    app::domain::retention::purge_submission(gone, ActorType::System, None).await?;
    assert_eq!(SubmissionSignal::find(signal).await?.expect("signal").review_note, None);
    app::domain::retention::purge_submission(flagged, ActorType::System, None).await?;
    let left: Option<i64> = db::query!("SELECT count(*) FROM submission_fingerprints WHERE submission_id = {gone}")
        .scalar()
        .await?;
    assert_eq!(left, Some(0));

    let later = apply(&acme, request_id, "oz@example.com", Some("+61400777888"), None, None).await?;
    assert!(signals_on(later).await?.is_empty());
    drop(mail);
    Ok(())
}

// --- Reviewing signals --------------------------------------------------------------------

async fn flagged_pair(org: &Org) -> laravel::Result<(Uuid, Uuid, Uuid)> {
    let request_id = role(org, &["clearance_id"]).await?;
    let first = apply(org, request_id, "pat@example.com", Some("+61400123123"), None, None).await?;
    let second = apply(org, request_id, "quinn@example.com", Some("+61400123123"), None, None).await?;
    Ok((request_id, first, second))
}

#[laravel::test]
async fn the_signals_panel_shows_on_the_application_and_counts_on_the_list(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-ui").await?;
    let (request_id, first, second) = flagged_pair(&acme).await?;
    let unlocked = unlock(&app, &acme.owner, &acme.key).await;

    app.get(format!("/dashboard/requests/{request_id}/submissions/{second}"))
        .acting_as(&acme.owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .component("dashboard/submissions/Show")
        .has_count("signals", 1)
        .equals("signals.0.kind", "shared_phone")
        .equals("signals.0.status", "open")
        .equals("signals.0.related.0.submissionId", json!(first))
        .equals("signals.0.hiddenRelated", 0)
        .equals("canReviewSignals", true);

    app.get(format!("/dashboard/requests/{request_id}"))
        .acting_as(&acme.owner)
        .with_cookies_from(&unlocked)
        .await
        .assert_inertia()
        .has_count("submissions", 2)
        .each("submissions", |row| row.equals("openSignals", 1).etc());
    drop(mail);
    Ok(())
}

#[laravel::test]
async fn dismissing_a_signal_needs_a_note_and_is_audited(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-dis").await?;
    let (_, _, second) = flagged_pair(&acme).await?;
    let signal = signals_on(second).await?.remove(0);
    let path = format!("/dashboard/submissions/{second}/signals/{}", signal.id);

    app.patch(&path)
        .acting_as(&acme.owner)
        .header("X-Inertia", "true")
        .header("Referer", "http://localhost:8000/dashboard")
        .form([("status", "dismissed")])
        .await
        .assert_status(303)
        .assert_session_has("action_error", "Add a short note saying why this isn't relevant.");
    assert_eq!(
        SubmissionSignal::find(signal.id).await?.expect("signal").status,
        SignalStatus::Open
    );

    app.patch(&path)
        .acting_as(&acme.owner)
        .form([
            ("status", "dismissed"),
            ("note", "Siblings sharing the family mobile; confirmed by phone."),
        ])
        .await
        .assert_redirect();
    let dismissed = SubmissionSignal::find(signal.id).await?.expect("signal");
    assert_eq!(dismissed.status, SignalStatus::Dismissed);
    assert_eq!(dismissed.reviewed_by.as_deref(), Some(acme.owner.id.as_str()));
    assert!(dismissed.review_note.is_some_and(|n| n.starts_with("Siblings")));

    let target = signal.id.to_string();
    let audit = db::query!(
        "SELECT action, actor_id, org_id FROM audit_events WHERE target_type = 'submission_signal' AND target_id = {target}"
    )
    .select_one()
    .await?
    .expect("audit event");
    assert_eq!(audit.try_get::<String>("action")?, "submission.signal.dismissed");
    assert_eq!(
        audit.try_get::<Option<String>>("actor_id")?.as_deref(),
        Some(acme.owner.id.as_str())
    );
    assert_eq!(audit.try_get::<Option<Uuid>>("org_id")?, Some(acme.id));

    // The other side of the pair is reviewed without a note...
    let first_signal = signals_on(signal.related_submission_ids.0[0]).await?.remove(0);
    app.patch(format!(
        "/dashboard/submissions/{}/signals/{}",
        first_signal.submission_id, first_signal.id
    ))
    .acting_as(&acme.owner)
    .form([("status", "reviewed")])
    .await
    .assert_redirect();
    assert_eq!(
        SubmissionSignal::find(first_signal.id).await?.expect("signal").status,
        SignalStatus::Reviewed
    );
    drop(mail);
    Ok(())
}

#[laravel::test]
async fn signals_follow_who_can_see_the_application(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-acl").await?;
    let globex = org("globex-acl").await?;
    let (_, first, second) = flagged_pair(&acme).await?;
    let signal = signals_on(second).await?.remove(0);
    let path = format!("/dashboard/submissions/{second}/signals/{}", signal.id);

    // Another recruiter's role: not theirs, so not found...
    let recruiter = member(&acme, "other.recruiter@acme-acl.test", OrgRole::Recruiter).await?;
    app.patch(&path)
        .acting_as(&recruiter)
        .form([("status", "reviewed")])
        .await
        .assert_not_found();

    // A reviewer it's shared with can read it but not decide it...
    let reviewer = member(&acme, "reviewer@acme-acl.test", OrgRole::Reviewer).await?;
    let reviewer_id = reviewer.id.clone();
    db::query!("INSERT INTO submission_shares (submission_id, user_id) VALUES ({second}, {reviewer_id})")
        .insert()
        .await?;
    let ctx = resolve_org_user(Some(&reviewer), None).await.expect("ctx");
    let seen = signals::for_submission(&ctx, second).await?;
    assert_eq!(seen.len(), 1);
    // ...and the related application they can't open is counted, not linked.
    assert!(seen[0].related.is_empty());
    assert_eq!(seen[0].hidden_related, 1);
    assert!(signals::for_submission(&ctx, first).await.is_err());
    app.patch(&path)
        .acting_as(&reviewer)
        .form([("status", "reviewed")])
        .await
        .assert_forbidden();

    // Another organisation sees nothing...
    app.patch(&path)
        .acting_as(&globex.owner)
        .form([("status", "dismissed"), ("note", "x")])
        .await
        .assert_not_found();
    assert_eq!(
        SubmissionSignal::find(signal.id).await?.expect("signal").status,
        SignalStatus::Open
    );
    drop(mail);
    Ok(())
}

// --- REST API -----------------------------------------------------------------------------

async fn api_key(org: &Org, scopes: &[&str]) -> laravel::Result<String> {
    let crk = parse_customer_key(&org.key).expect("key").to_vec();
    let vault = keys::active_vault("organisation", org.id).await?.expect("vault");
    let scopes: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
    Ok(app::api::keys::issue(
        app::api::keys::Owner::Organisation,
        org.id,
        &org.owner.id,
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

#[laravel::test]
async fn the_api_exposes_triage_and_signals(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let acme = org("acme-api").await?;
    let globex = org("globex-api").await?;
    let request_id = role(&acme, &["clearance_level"]).await?;
    let first = apply(
        &acme,
        request_id,
        "rae@example.com",
        Some("+61400321321"),
        None,
        Some("tspa"),
    )
    .await?;
    let second = apply(
        &acme,
        request_id,
        "sam@example.com",
        Some("+61400321321"),
        None,
        Some("none"),
    )
    .await?;
    let ctx = resolve_org_user(Some(&acme.owner), None).await.expect("ctx");
    app::domain::triage::set_min_clearance(&ctx, request_id, Some("nv1")).await?;
    let key = api_key(&acme, &["submissions:read", "submissions:write"]).await?;

    let listed = app
        .get(format!("/api/v1/requests/{request_id}/submissions?triage=missing"))
        .token(&key)
        .await;
    listed.assert_ok();
    let rows = listed.json()["submissions"].clone();
    assert_eq!(rows.as_array().map(Vec::len), Some(1));
    assert_eq!(rows[0]["id"], json!(second));
    assert_eq!(rows[0]["triage"]["status"], "missing");
    assert_eq!(rows[0]["signals"][0]["kind"], "shared_phone");
    assert_eq!(rows[0]["signals"][0]["severity"], "warn");

    let all = app
        .get(format!("/api/v1/requests/{request_id}/submissions"))
        .token(&key)
        .await;
    assert_eq!(all.json()["submissions"].as_array().map(Vec::len), Some(2));

    let detail = app
        .get(format!("/api/v1/submissions/{first}/signals"))
        .token(&key)
        .await;
    detail.assert_ok();
    let signal_id = detail.json()["signals"][0]["id"].as_str().expect("id").to_owned();

    app.patch(format!("/api/v1/submissions/{first}/signals/{signal_id}"))
        .token(&key)
        .json(json!({ "status": "dismissed" }))
        .await
        .assert_status(422);
    app.patch(format!("/api/v1/submissions/{first}/signals/{signal_id}"))
        .token(&key)
        .json(json!({ "status": "dismissed", "note": "Same agency contact number." }))
        .await
        .assert_ok()
        .assert_json_path("status", "dismissed");

    let outsider = api_key(&globex, &["submissions:read"]).await?;
    app.get(format!("/api/v1/submissions/{first}/signals"))
        .token(&outsider)
        .await
        .assert_not_found();

    let read_only = api_key(&acme, &["submissions:read"]).await?;
    app.patch(format!("/api/v1/submissions/{first}/signals/{signal_id}"))
        .token(&read_only)
        .json(json!({ "status": "reviewed" }))
        .await
        .assert_forbidden();

    let spec = app.get("/api/v1/openapi.json").await;
    assert!(spec.json()["paths"]["/submissions/{id}/signals"]["get"].is_object());
    assert_eq!(
        spec.json()["paths"]["/requests/{id}/submissions"]["get"]["parameters"][0]["name"],
        "triage"
    );
    drop(mail);
    Ok(())
}
