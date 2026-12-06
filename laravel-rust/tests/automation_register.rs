use std::collections::BTreeSet;
use std::path::Path;

use app::access::guards::{OrgContext, resolve_org_user};
use app::api::keys::{self, Owner};
use app::crypto::keys::{self as crypto_keys, NewVault};
use app::crypto::vault::random_bytes;
use app::domain::automation::{self, NOT_DECISIONS, REGISTRY, REGISTRY_VERSION};
use app::domain::automation_register::{self, disclosure_text};
use app::domain::requests;
use app::models::{
    AutomationDisclosure, AutomationRegisterEntry, DecisionType, JobRequest, Membership, OrgRole, Organisation,
    Submission, User,
};
use laravel::db::{self, Json};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::json;

// --- Registry completeness ------------------------------------------------------------------

fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).expect("source dir") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push((
                path.display().to_string(),
                std::fs::read_to_string(&path).expect("source file"),
            ));
        }
    }
}

/// Every queued job, scheduled task, and public matching or scanning function, named the way
/// registry entries cite them.
fn automated_code() -> BTreeSet<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    let job = regex::Regex::new(r#"(?m)^#\[job\(.*\bname\s*=\s*"([^"]+)""#).expect("regex");
    let schedule = regex::Regex::new(r#"\.name\("([^"]+)"\)"#).expect("regex");
    let public_fn = regex::Regex::new(r"(?m)^pub (?:async )?fn (\w+)").expect("regex");

    let mut found = BTreeSet::new();
    for (path, text) in &files {
        found.extend(job.captures_iter(text).map(|c| format!("job:{}", &c[1])));
        if path.ends_with("console/mod.rs") {
            found.extend(schedule.captures_iter(text).map(|c| format!("schedule:{}", &c[1])));
        }
        for (suffix, module) in [("domain/matching.rs", "matching"), ("documents/scan.rs", "scan")] {
            if path.ends_with(suffix) {
                found.extend(
                    public_fn
                        .captures_iter(text)
                        .filter(|c| !matches!(&c[1], "ready" | "sniff"))
                        .map(|c| format!("fn:{module}::{}", &c[1])),
                );
            }
        }
    }
    found
}

#[test]
fn every_automated_module_is_registered() {
    let code = automated_code();
    assert!(
        code.contains("fn:matching::evaluate"),
        "scanner found matching: {code:?}"
    );
    assert!(code.contains("job:job-alerts.role-listed"));
    assert!(code.contains("schedule:retention-purge"));

    let registered: BTreeSet<String> = REGISTRY
        .iter()
        .flat_map(|p| p.sources.iter())
        .chain(NOT_DECISIONS.iter().map(|(source, _)| source))
        .map(|s| s.to_string())
        .collect();

    let missing: Vec<&String> = code.difference(&registered).collect();
    assert!(
        missing.is_empty(),
        "Automation missing from src/domain/automation.rs: {missing:?}. Add a SystemProcess to REGISTRY, or a NOT_DECISIONS line saying why it decides nothing about a person."
    );
    let stale: Vec<&String> = registered.difference(&code).collect();
    assert!(stale.is_empty(), "Registry cites code that no longer exists: {stale:?}");
}

#[test]
fn registry_entries_are_complete_and_unique() {
    let mut keys = BTreeSet::new();
    for process in REGISTRY {
        assert!(keys.insert(process.key), "duplicate key {}", process.key);
        for text in [
            process.name,
            process.what_it_does,
            process.decision_reason,
            process.human_oversight,
            process.opt_out,
        ] {
            assert!(!text.trim().is_empty(), "{} has a blank field", process.key);
        }
        assert!(!process.personal_information.is_empty(), "{}", process.key);
        assert!(!process.sources.is_empty(), "{}", process.key);
    }
    assert_eq!(
        automation::find(automation::MATCHED_ROLE_ALERTS).map(|p| p.decision_type),
        Some(DecisionType::SolelyAutomated)
    );
}

// --- Disclosure grouping ------------------------------------------------------------------

fn item(name: &str, kind: DecisionType, enabled: bool, pi: &[&str]) -> automation::RegisterItem {
    automation::RegisterItem {
        id: None,
        key: name.to_lowercase(),
        source: "organisation",
        name: name.into(),
        what_it_does: format!("{name} does a thing."),
        personal_information: pi.iter().map(|s| s.to_string()).collect(),
        decision_type: kind,
        decision_label: kind.label(),
        decision_reason: None,
        human_oversight: "A recruiter reviews it.".into(),
        opt_out: "Email us.".into(),
        enabled,
    }
}

#[test]
fn disclosure_groups_kinds_solely_and_assisted_decisions() {
    let items = vec![
        item(
            "Alerts",
            DecisionType::SolelyAutomated,
            true,
            &["Skills", "Email address"],
        ),
        item(
            "Ranker",
            DecisionType::SubstantiallyAssists,
            true,
            &["Resume content", "skills"],
        ),
        item("Purge", DecisionType::NotSignificant, true, &["Application answers"]),
        item("Old tool", DecisionType::SolelyAutomated, false, &["Phone number"]),
    ];
    let text = disclosure_text("Acme", &items);

    let kinds = text.find("Kinds of personal information").expect("kinds heading");
    let solely = text
        .find("Decisions made solely by a computer program:")
        .expect("solely heading");
    let assisted = text
        .find("Decisions where a computer program substantially assists a person:")
        .expect("assisted heading");
    assert!(kinds < solely && solely < assisted);

    let solely_section = &text[solely..assisted];
    assert!(solely_section.contains("Alerts:"));
    assert!(!solely_section.contains("Ranker:"));
    assert!(text[assisted..].contains("Ranker:"));

    assert!(text[kinds..solely].contains("- Skills\n"));
    assert_eq!(
        text.matches("kills\n").count(),
        1,
        "kinds are de-duplicated case-insensitively"
    );
    assert!(
        !text.contains("Application answers"),
        "not-significant entries are left out"
    );
    assert!(
        !text.contains("Old tool") && !text.contains("Phone number"),
        "disabled entries are left out"
    );
    assert!(text.contains("A person makes every shortlisting decision"));

    let none = disclosure_text(
        "Acme",
        &[item("Purge", DecisionType::NotSignificant, true, &["Answers"])],
    );
    assert!(none.contains("does not use computer programs"));
    assert!(!none.contains("Decisions made solely"));
}

// --- Fixtures -----------------------------------------------------------------------------

struct Tenant {
    org: Organisation,
    owner: User,
    crk: Vec<u8>,
    vault_id: laravel::str::Uuid,
}

async fn tenant(slug: &str) -> laravel::Result<Tenant> {
    let owner = create!(User::factory().org() { email: format!("owner@{slug}.test") }).await?;
    let org = create!(Organisation { name: slug, slug: slug }).await?;
    let (org_id, user_id) = (org.id, owner.id.clone());
    create!(Membership {
        org_id,
        user_id: &user_id,
        role: OrgRole::Owner
    })
    .await?;
    let crk = random_bytes::<32>().to_vec();
    let vault = crypto_keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;
    Ok(Tenant {
        org,
        owner,
        crk,
        vault_id: vault.id,
    })
}

async fn member(tenant: &Tenant, email: &str, role: OrgRole) -> laravel::Result<User> {
    let user = create!(User::factory().org() { email: email }).await?;
    let (org_id, user_id) = (tenant.org.id, user.id.clone());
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

fn entry_form(name: &str) -> Vec<(&'static str, String)> {
    vec![
        ("name", name.to_owned()),
        ("description", "Ranks CVs before a recruiter reads them.".into()),
        ("personal_information", "Resume content\nWork history".into()),
        ("decision_type", "substantially_assists".into()),
        ("human_oversight", "A recruiter reads every CV.".into()),
        ("opt_out", "Email privacy@acme.test.".into()),
        ("enabled", "on".into()),
    ]
}

async fn enable_alerts(org_id: laravel::str::Uuid, by: &str) -> laravel::Result<()> {
    db::query!("INSERT INTO recruiter_match_settings (org_id, enabled, minimum_match_score, updated_by) VALUES ({org_id}, true, 50, {by})")
        .insert()
        .await?;
    Ok(())
}

// --- Org entries: CRUD, RBAC, tenant isolation --------------------------------------------

#[laravel::test]
async fn managers_keep_org_entries_and_every_change_is_audited(app: Application) -> laravel::Result<()> {
    let acme = tenant("acme").await?;
    let compliance = member(&acme, "compliance@acme.test", OrgRole::Compliance).await?;

    app.get("/dashboard/settings/automation")
        .acting_as(&acme.owner)
        .await
        .assert_inertia()
        .component("dashboard/AutomationRegister")
        .equals("canManage", true)
        .equals("registryVersion", REGISTRY_VERSION)
        .has("items");

    app.post("/dashboard/settings/automation/entries")
        .acting_as(&compliance)
        .form(entry_form("External AI CV ranker"))
        .await
        .assert_redirect();
    let entry = AutomationRegisterEntry::query().first().await?.expect("entry");
    assert_eq!(entry.org_id, acme.org.id);
    assert_eq!(entry.decision_type, DecisionType::SubstantiallyAssists);
    assert_eq!(entry.personal_information.0, vec!["Resume content", "Work history"]);

    let mut form = entry_form("SEEK screening questions");
    form.push(("decision_reason", "Only checks a yes/no answer.".into()));
    form[3].1 = "not_significant".into();
    app.patch(format!("/dashboard/settings/automation/entries/{}", entry.id))
        .acting_as(&acme.owner)
        .form(form)
        .await
        .assert_redirect();
    let entry = AutomationRegisterEntry::find(entry.id).await?.expect("entry");
    assert_eq!(entry.name, "SEEK screening questions");
    assert_eq!(entry.decision_type, DecisionType::NotSignificant);

    app.delete(format!("/dashboard/settings/automation/entries/{}", entry.id))
        .acting_as(&acme.owner)
        .await
        .assert_redirect();
    assert!(AutomationRegisterEntry::find(entry.id).await?.is_none());

    let (org_id, target) = (acme.org.id, entry.id.to_string());
    let actions: Vec<String> =
        db::query!("SELECT action FROM audit_events WHERE org_id = {org_id} AND target_id = {target} ORDER BY seq")
            .select()
            .await?
            .iter()
            .map(|r| r.try_get("action"))
            .collect::<laravel::Result<_>>()?;
    assert_eq!(
        actions,
        vec![
            "automation_register.entry_created",
            "automation_register.entry_updated",
            "automation_register.entry_deleted"
        ]
    );
    Ok(())
}

#[laravel::test]
async fn not_significant_entries_need_a_reason(_app: Application) -> laravel::Result<()> {
    let acme = tenant("acme").await?;
    let result = automation_register::create_entry(
        &ctx(&acme.owner).await,
        automation_register::EntryInput {
            name: "Spreadsheet".into(),
            description: "Sorts applicants by date.".into(),
            personal_information: vec!["Name".into()],
            decision_type: DecisionType::NotSignificant,
            decision_reason: Some("  ".into()),
            human_oversight: "A recruiter.".into(),
            opt_out: "Email us.".into(),
            enabled: true,
        },
    )
    .await;
    assert_eq!(result.expect_err("refused").status().as_u16(), 422);
    assert_eq!(AutomationRegisterEntry::query().count().await?, 0);
    Ok(())
}

#[laravel::test]
async fn reviewers_and_recruiters_can_read_but_not_change_the_register(app: Application) -> laravel::Result<()> {
    let acme = tenant("acme").await?;
    let reviewer = member(&acme, "reviewer@acme.test", OrgRole::Reviewer).await?;
    let recruiter = member(&acme, "recruiter@acme.test", OrgRole::Recruiter).await?;
    let id = automation_register::create_entry(
        &ctx(&acme.owner).await,
        automation_register::EntryInput {
            name: "CV ranker".into(),
            description: "Ranks CVs.".into(),
            personal_information: vec!["Resume content".into()],
            decision_type: DecisionType::SubstantiallyAssists,
            decision_reason: None,
            human_oversight: "A recruiter.".into(),
            opt_out: "Email us.".into(),
            enabled: true,
        },
    )
    .await?;

    app.get("/dashboard/settings/automation")
        .acting_as(&reviewer)
        .await
        .assert_inertia()
        .equals("canManage", false);

    for user in [&reviewer, &recruiter] {
        app.post("/dashboard/settings/automation/entries")
            .acting_as(user)
            .form(entry_form("Sneaky"))
            .await
            .assert_status(403);
        app.patch(format!("/dashboard/settings/automation/entries/{id}"))
            .acting_as(user)
            .form(entry_form("Renamed"))
            .await
            .assert_status(403);
        app.delete(format!("/dashboard/settings/automation/entries/{id}"))
            .acting_as(user)
            .await
            .assert_status(403);
        app.post("/dashboard/settings/automation/disclosures")
            .acting_as(user)
            .await
            .assert_status(403);
    }

    assert_eq!(AutomationRegisterEntry::query().count().await?, 1);
    assert_eq!(
        AutomationRegisterEntry::find(id).await?.expect("entry").name,
        "CV ranker"
    );
    assert_eq!(AutomationDisclosure::query().count().await?, 0);
    Ok(())
}

#[laravel::test]
async fn organisations_cannot_see_or_change_each_others_entries(app: Application) -> laravel::Result<()> {
    let acme = tenant("acme").await?;
    let globex = tenant("globex").await?;
    app.post("/dashboard/settings/automation/entries")
        .acting_as(&acme.owner)
        .form(entry_form("Acme private ranker"))
        .await
        .assert_redirect();
    let entry = AutomationRegisterEntry::query().first().await?.expect("entry");

    let page = app.get("/dashboard/settings/automation").acting_as(&globex.owner).await;
    assert!(!page.text().contains("Acme private ranker"));

    app.patch(format!("/dashboard/settings/automation/entries/{}", entry.id))
        .acting_as(&globex.owner)
        .form(entry_form("Hijacked"))
        .await
        .assert_status(404);
    app.delete(format!("/dashboard/settings/automation/entries/{}", entry.id))
        .acting_as(&globex.owner)
        .await
        .assert_status(404);
    assert_eq!(
        AutomationRegisterEntry::find(entry.id).await?.expect("entry").name,
        "Acme private ranker"
    );

    let globex_items = automation_register::register(globex.org.id).await?;
    assert!(globex_items.iter().all(|i| i.source == "recruvault"));
    Ok(())
}

// --- Disclosure snapshots -----------------------------------------------------------------

#[laravel::test]
async fn each_generated_disclosure_is_a_hashed_audited_snapshot(app: Application) -> laravel::Result<()> {
    let acme = tenant("acme").await?;
    enable_alerts(acme.org.id, &acme.owner.id).await?;

    app.post("/dashboard/settings/automation/disclosures")
        .acting_as(&acme.owner)
        .await
        .assert_redirect();
    app.post("/dashboard/settings/automation/entries")
        .acting_as(&acme.owner)
        .form(entry_form("External AI CV ranker"))
        .await
        .assert_redirect();
    app.post("/dashboard/settings/automation/disclosures")
        .acting_as(&acme.owner)
        .await
        .assert_redirect();

    let rows = AutomationDisclosure::query()
        .filter(AutomationDisclosure::org_id.eq(acme.org.id))
        .order_by(AutomationDisclosure::version.asc())
        .get()
        .await?;
    assert_eq!(rows.iter().map(|r| r.version).collect::<Vec<_>>(), vec![1, 2]);
    for row in &rows {
        assert_eq!(row.sha256, automation_register::sha256(&row.body));
        assert_eq!(row.registry_version, REGISTRY_VERSION);
        assert_eq!(row.generated_by, acme.owner.id);
        assert!(row.body.contains("Matched role alerts"));
        assert!(row.body.contains("Last updated"));
    }
    assert!(!rows[0].body.contains("External AI CV ranker"));
    assert!(rows[1].body.contains("External AI CV ranker"));

    let org_id = acme.org.id;
    let audited = db::query!(
        "SELECT count(*) FROM audit_events WHERE org_id = {org_id} AND action = 'automation_register.disclosure_generated'"
    )
    .scalar::<i64>()
    .await?;
    assert_eq!(audited, Some(2));

    app.get("/dashboard/settings/automation")
        .acting_as(&acme.owner)
        .await
        .assert_inertia()
        .equals("disclosures.0.version", 2)
        .equals("disclosures.1.version", 1);

    assert!(app::audit::verify_chain(Some(acme.org.id)).await?.ok);
    Ok(())
}

#[laravel::test]
async fn system_entries_follow_org_settings(_app: Application) -> laravel::Result<()> {
    let acme = tenant("acme").await?;
    let alerts = |items: &[automation::RegisterItem]| {
        items
            .iter()
            .find(|i| i.key == automation::MATCHED_ROLE_ALERTS)
            .map(|i| i.enabled)
    };
    assert_eq!(alerts(&automation_register::register(acme.org.id).await?), Some(false));
    let notice = automation_register::candidate_notice(acme.org.id).await?;
    assert!(notice.automation.iter().all(|i| i.name != "Matched role alerts"));

    enable_alerts(acme.org.id, &acme.owner.id).await?;
    assert_eq!(alerts(&automation_register::register(acme.org.id).await?), Some(true));
    let notice = automation_register::candidate_notice(acme.org.id).await?;
    assert!(notice.automation.iter().any(|i| i.name == "Matched role alerts"));
    assert!(
        notice
            .automation
            .iter()
            .all(|i| i.name != "Scheduled retention deletion")
    );
    Ok(())
}

// --- Human-decision logging ---------------------------------------------------------------

#[laravel::test]
async fn stage_changes_record_the_human_decision_and_any_contributing_automation(
    _app: Application,
) -> laravel::Result<()> {
    let acme = tenant("acme").await?;
    let owner_ctx = ctx(&acme.owner).await;
    let role = create!(JobRequest {
        org_id: acme.org.id,
        created_by: &acme.owner.id,
        title: "Cleared analyst",
        skills: Json(vec!["rust".to_string()]),
    })
    .await?;

    let mut submissions = Vec::new();
    for email in ["alerted@example.com", "direct@example.com"] {
        let seeker = create!(User::factory() { email: email }).await?;
        let seeker_id = seeker.id.clone();
        let account: laravel::str::Uuid =
            db::query!("INSERT INTO candidate_accounts (user_id) VALUES ({seeker_id}) RETURNING id")
                .scalar()
                .await?
                .expect("account");
        let submission = create!(Submission {
            request_id: role.id,
            candidate_account_id: Some(account),
            responder_email: Some(email.to_owned()),
            status: app::models::SubmissionStatus::Received,
        })
        .await?;
        submissions.push((submission.id, account));
    }

    let (alerted, alerted_account) = submissions[0];
    let (org_id, role_id) = (acme.org.id, role.id);
    db::query!(
        "INSERT INTO job_match_notifications (org_id, request_id, candidate_account_id, match_score, status, sent_at)
         VALUES ({org_id}, {role_id}, {alerted_account}, 100, 'sent', now())"
    )
    .insert()
    .await?;

    requests::set_submission_status(&owner_ctx, alerted, "shortlisted", false).await?;
    requests::set_submission_status(&owner_ctx, submissions[1].0, "shortlisted", false).await?;

    let metadata = async |submission: laravel::str::Uuid| -> laravel::Result<serde_json::Value> {
        let target = submission.to_string();
        Ok(db::query!(
            "SELECT metadata FROM audit_events WHERE target_id = {target} AND action = 'submission.status.shortlisted'"
        )
        .scalar::<serde_json::Value>()
        .await?
        .expect("audit metadata"))
    };

    let decided = metadata(alerted).await?;
    assert_eq!(decided["decision"]["decidedBy"], "human");
    assert_eq!(decided["decision"]["actorId"], json!(acme.owner.id));
    assert_eq!(decided["decision"]["status"], "shortlisted");
    assert_eq!(decided["decision"]["automationContributed"], true);
    assert_eq!(decided["decision"]["automation"], json!(["matched_role_alerts"]));
    assert_eq!(decided["decision"]["registryVersion"], REGISTRY_VERSION);

    let direct = metadata(submissions[1].0).await?;
    assert_eq!(direct["decision"]["automationContributed"], false);
    assert_eq!(direct["decision"]["automation"], json!([]));

    assert!(
        app::audit::verify_chain(Some(acme.org.id)).await?.ok,
        "metadata stays outside the hash"
    );
    Ok(())
}

// --- API ----------------------------------------------------------------------------------

async fn api_key(tenant: &Tenant, scopes: &[&str]) -> laravel::Result<String> {
    let scopes: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
    Ok(keys::issue(
        Owner::Organisation,
        tenant.org.id,
        &tenant.owner.id,
        "agent",
        &scopes,
        30,
        &tenant.crk,
        tenant.vault_id,
        None,
    )
    .await?
    .key)
}

#[laravel::test]
async fn the_api_exposes_the_register_read_only_per_tenant(app: Application) -> laravel::Result<()> {
    let acme = tenant("acme").await?;
    let globex = tenant("globex").await?;
    app.post("/dashboard/settings/automation/entries")
        .acting_as(&acme.owner)
        .form(entry_form("Acme private ranker"))
        .await
        .assert_redirect();
    automation_register::generate_disclosure(&ctx(&acme.owner).await).await?;

    let acme_key = api_key(&acme, &["register:read"]).await?;
    let read = app.get("/api/v1/automation-register").token(&acme_key).await;
    read.assert_ok();
    let body = read.json();
    assert_eq!(body["registryVersion"], REGISTRY_VERSION);
    assert_eq!(body["latestDisclosure"]["version"], 1);
    assert!(
        body["items"]
            .as_array()
            .expect("items")
            .iter()
            .any(|i| i["name"] == "Acme private ranker" && i["source"] == "organisation")
    );

    let globex_key = api_key(&globex, &["register:read"]).await?;
    let theirs = app.get("/api/v1/automation-register").token(&globex_key).await;
    theirs.assert_ok();
    assert!(!theirs.text().contains("Acme private ranker"));
    assert!(theirs.json()["latestDisclosure"].is_null());

    let unscoped = api_key(&acme, &["roles:read"]).await?;
    app.get("/api/v1/automation-register")
        .token(&unscoped)
        .await
        .assert_status(403);
    app.get("/api/v1/automation-register").await.assert_status(401);

    let spec = app.get("/api/v1/openapi.json").await.json();
    assert_eq!(
        spec["paths"]["/automation-register"]["get"]["x-required-scope"],
        "register:read"
    );
    Ok(())
}
