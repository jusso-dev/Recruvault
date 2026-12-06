//! The job seeker's workspace pages: overview, applications, career documents, and profile.

use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::{Value, json};

use crate::access::guards;
use crate::domain::fields::{WALLET_DOCUMENT_KINDS, wallet_item_types};
use crate::http::shell;
use crate::models::User;

const ACTIVE: [&str; 8] = [
    "started",
    "received",
    "under_review",
    "shortlisted",
    "interview",
    "offer",
    "accepted",
    "follow_up",
];

/// Six calendar months of events, oldest first, labelled by month start.
fn month_series(dates: &[Timestamp], now: Timestamp) -> Vec<Value> {
    let (year, month): (i32, i32) = (
        now.strftime("%Y").to_string().parse().unwrap_or(1970),
        now.strftime("%m").to_string().parse().unwrap_or(1),
    );
    let start_of = |offset: i32| {
        let index = year * 12 + (month - 1) - offset;
        format!(
            "{:04}-{:02}-01T00:00:00Z",
            index.div_euclid(12),
            index.rem_euclid(12) + 1
        )
        .parse::<Timestamp>()
        .ok()
    };
    (0..6)
        .rev()
        .filter_map(|offset| {
            let (start, end) = (start_of(offset)?, start_of(offset - 1)?);
            Some(json!({
                "start": start,
                "value": dates.iter().filter(|d| **d >= start && **d < end).count(),
            }))
        })
        .collect()
}

pub async fn overview(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let (ctx, _) = guards::require_unlocked_candidate(Some(&user)).await?;
    let account = ctx.candidate_account_id;

    let items: i64 = db::query!("SELECT count(*) FROM wallet_items WHERE candidate_account_id = {account}")
        .scalar()
        .await?
        .unwrap_or(0);
    let documents = db::query!("SELECT kind, scan_status FROM wallet_documents WHERE candidate_account_id = {account}")
        .select()
        .await?;
    let docs: Vec<(String, String)> = documents
        .iter()
        .filter_map(|r| Some((r.try_get("kind").ok()?, r.try_get("scan_status").ok()?)))
        .collect();
    let share_dates: Vec<Timestamp> =
        db::query!("SELECT consented_at FROM wallet_shares WHERE candidate_account_id = {account}")
            .select()
            .await?
            .iter()
            .filter_map(|r| r.try_get("consented_at").ok())
            .collect();
    let applications = db::query!(
        "SELECT s.id, CASE WHEN s.status = 'declined' AND EXISTS (SELECT 1 FROM courtesy_messages m WHERE m.submission_id = s.id AND m.kind = 'not_progressing' AND m.status = 'scheduled') THEN 'under_review' ELSE s.status END AS status, s.created_at, r.title, r.expires_at, o.name AS org_name
         FROM submissions s JOIN requests r ON r.id = s.request_id JOIN organisations o ON o.id = r.org_id
         WHERE s.candidate_account_id = {account} ORDER BY s.updated_at DESC"
    )
    .select()
    .await?;
    let saved: i64 = db::query!("SELECT count(*) FROM saved_roles WHERE candidate_account_id = {account}")
        .scalar()
        .await?
        .unwrap_or(0);

    let statuses: Vec<String> = applications.iter().filter_map(|r| r.try_get("status").ok()).collect();
    let count = |set: &[&str]| statuses.iter().filter(|s| set.contains(&s.as_str())).count();
    let career: Vec<&(String, String)> = docs
        .iter()
        .filter(|(kind, _)| WALLET_DOCUMENT_KINDS.iter().any(|(k, _)| k == kind))
        .collect();
    let has_resume = docs.iter().any(|(kind, scan)| kind == "resume" && scan == "clean");
    let item_types = wallet_item_types().count() as i64;
    let readiness = ((items + i64::from(has_resume)) as f64 / (item_types + 1) as f64 * 100.0).round() as i64;

    let mut events: Vec<Timestamp> = applications
        .iter()
        .filter_map(|r| r.try_get("created_at").ok())
        .collect();
    events.extend(share_dates.iter().copied());
    let now: Timestamp = laravel::now().into();

    let recent = applications
        .iter()
        .take(5)
        .map(|r| {
            Ok(json!({
                "id": r.try_get::<Uuid>("id")?, "status": r.try_get::<String>("status")?,
                "requestTitle": r.try_get::<String>("title")?, "orgName": r.try_get::<String>("org_name")?,
                "expiresAt": r.try_get::<Option<Timestamp>>("expires_at")?,
            }))
        })
        .collect::<laravel::Result<Vec<_>>>()?;

    let decision_orgs = db::query!(
        "SELECT DISTINCT o.id, o.name FROM submissions s JOIN requests r ON r.id = s.request_id
         JOIN organisations o ON o.id = r.org_id WHERE s.candidate_account_id = {account} ORDER BY o.name"
    )
    .select()
    .await?;
    let mut decision_notices = Vec::new();
    for row in &decision_orgs {
        let notice = crate::domain::automation_register::candidate_notice(row.try_get("id")?).await?;
        decision_notices.push(json!({ "orgName": row.try_get::<String>("name")?, "automation": notice.automation }));
    }

    Ok(inertia::render(
        "seeker/Overview",
        props! {
            shell => shell::seeker(&ctx),
            firstName => ctx.user_name.split_whitespace().next().unwrap_or("there").to_owned(),
            metrics => json!({
                "activeApplications": count(&ACTIVE),
                "applications": statuses.len(),
                "saved": saved,
                "readiness": readiness,
                "hasResume": has_resume,
                "careerDocuments": career.len(),
                "cleanCareerDocuments": career.iter().filter(|(_, scan)| scan == "clean").count(),
                "events": events.len(),
                "drafts": count(&["started"]),
                "followUps": count(&["follow_up"]),
                "missingCredentials": (item_types - items).max(0),
                "pendingDocuments": docs.iter().filter(|(_, scan)| scan == "pending" || scan == "scanning").count(),
            }),
            activity => month_series(&events, now),
            distribution => json!([
                { "label": "Review", "value": count(&["received", "under_review", "follow_up"]), "tone": "review" },
                { "label": "Shortlisted", "value": count(&["shortlisted"]), "tone": "shortlisted" },
                { "label": "Interview", "value": count(&["interview"]), "tone": "interview" },
                { "label": "Offer", "value": count(&["offer", "accepted"]), "tone": "offer" },
                { "label": "Placed", "value": count(&["placed"]), "tone": "placed" },
            ]),
            recent => recent,
            representations => crate::domain::representation::for_candidate(&ctx, user.email_verified).await?,
            decisionNotices => decision_notices,
            talentPool => crate::http::handlers::talent_pool::seeker_props(account).await?,
        },
    ))
}

pub async fn documents(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let (ctx, _) = guards::require_unlocked_candidate(Some(&user)).await?;
    let account = ctx.candidate_account_id;
    let kinds: Vec<&str> = WALLET_DOCUMENT_KINDS.iter().map(|(k, _)| *k).collect();
    let documents = db::query!(
        "SELECT id, kind, file_name, scan_status, created_at FROM wallet_documents
         WHERE candidate_account_id = {account} AND kind IN ({...kinds}) ORDER BY created_at DESC"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(json!({
            "id": r.try_get::<Uuid>("id")?, "kind": r.try_get::<String>("kind")?,
            "fileName": r.try_get::<String>("file_name")?, "scanStatus": r.try_get::<String>("scan_status")?,
            "createdAt": r.try_get::<Timestamp>("created_at")?,
        }))
    })
    .collect::<laravel::Result<Vec<_>>>()?;
    let types: Vec<Value> = WALLET_DOCUMENT_KINDS
        .iter()
        .map(|(kind, label)| json!({ "type": kind, "label": label }))
        .collect();

    Ok(inertia::render(
        "seeker/Documents",
        props! { shell => shell::seeker(&ctx), documents => documents, types => types },
    ))
}

pub async fn wallet(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    use crate::crypto::keys::{self, KeyMaterial};

    let (ctx, vault) = guards::require_unlocked_candidate(Some(&user)).await?;
    let account = ctx.candidate_account_id;
    let clearance = crate::domain::clearance::load(account, vault.crk.clone()).await?;
    let material = KeyMaterial::crk(vault.crk);
    let types: Vec<Value> = wallet_item_types()
        .filter_map(|f| Some(json!({ "type": f.wallet_type?, "label": f.label })))
        .collect();
    let label_for = |kind: &str| {
        types
            .iter()
            .find(|t| t["type"] == kind)
            .and_then(|t| t["label"].as_str())
            .unwrap_or(kind)
            .to_owned()
    };

    let mut items = Vec::new();
    for row in
        db::query!("SELECT id, type, value_encrypted, dek_id FROM wallet_items WHERE candidate_account_id = {account}")
            .select()
            .await?
    {
        let kind: String = row.try_get("type")?;
        let value = match keys::data_key(row.try_get("dek_id")?, &material).await {
            Ok(dek) => keys::decrypt_field_with_key(&row.try_get::<String>("value_encrypted")?, &dek)
                .unwrap_or_else(|_| "(unavailable)".into()),
            Err(_) => "(unavailable)".into(),
        };
        items
            .push(json!({ "id": row.try_get::<Uuid>("id")?, "type": kind, "label": label_for(&kind), "value": value }));
    }

    // Withdrawing doesn't delete the organisation's copy; it stays until their retention purges it.
    let shares = db::query!(
        "SELECT ws.id, ws.consented_at, ws.revoked_at, o.name AS org_name, o.retention_days, o.purge_on_close,
                r.status AS request_status, r.closed_at, r.expires_at, s.submitted_at, s.purged_at
         FROM wallet_shares ws JOIN organisations o ON o.id = ws.org_id
         JOIN submissions s ON s.id = ws.submission_id JOIN requests r ON r.id = s.request_id
         WHERE ws.candidate_account_id = {account} ORDER BY ws.consented_at DESC"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        let kept_until = crate::domain::retention::expected_purge_date(
            r.try_get("retention_days")?,
            r.try_get("purge_on_close")?,
            &r.try_get::<String>("request_status")?,
            r.try_get("closed_at")?,
            r.try_get("expires_at")?,
            r.try_get("submitted_at")?,
        );
        Ok(json!({
            "id": r.try_get::<Uuid>("id")?, "orgName": r.try_get::<String>("org_name")?,
            "consentedAt": r.try_get::<Timestamp>("consented_at")?,
            "revoked": r.try_get::<Option<Timestamp>>("revoked_at")?.is_some(),
            "purged": r.try_get::<Option<Timestamp>>("purged_at")?.is_some(),
            "keptUntil": kept_until,
        }))
    })
    .collect::<laravel::Result<Vec<_>>>()?;

    let profile = db::query!(
        "SELECT discoverable, clearance_level, location, skills FROM discovery_profiles WHERE candidate_account_id = {account}"
    )
    .select_one()
    .await?
    .map(|r| {
        Ok::<_, laravel::Error>(json!({
            "discoverable": r.try_get::<bool>("discoverable")?,
            "clearanceLevel": r.try_get::<Option<String>>("clearance_level")?,
            "location": r.try_get::<Option<String>>("location")?,
            "skills": r.try_get::<db::Json<Vec<String>>>("skills")?.0,
        }))
    })
    .transpose()?;

    Ok(inertia::render(
        "seeker/Wallet",
        props! {
            shell => shell::seeker(&ctx), items => items, types => types, shares => shares, profile => profile,
            clearance => clearance,
        },
    ))
}

#[laravel::query]
pub struct RolesQuery {
    pub q: Option<String>,
    pub location: Option<String>,
    pub employment: Option<String>,
    pub view: Option<String>,
    pub min_salary: Option<String>,
    pub sort: Option<String>,
}

/// Roles a job seeker can see: invitations to their address, roles they've responded to or
/// saved or been alerted to, and roles those organisations list. Never an open job board.
pub async fn roles(Authenticated(user): Authenticated<User>, Query(query): Query<RolesQuery>) -> laravel::Result<Page> {
    use std::collections::HashSet;

    let (ctx, _) = guards::require_unlocked_candidate(Some(&user)).await?;
    let account = ctx.candidate_account_id;
    let email = ctx.user_email.to_lowercase();

    let ids = |rows: Vec<db::AnyRow>, column: &str| -> HashSet<Uuid> {
        rows.iter().filter_map(|r| r.try_get(column).ok()).collect()
    };
    let matched = db::query!(
        "SELECT request_id, match_score FROM job_match_notifications WHERE candidate_account_id = {account} AND status = 'sent'"
    )
    .select()
    .await?;
    let saved = ids(
        db::query!("SELECT request_id FROM saved_roles WHERE candidate_account_id = {account}")
            .select()
            .await?,
        "request_id",
    );
    // A "not progressing" decision held for 24 hours stays undoable, so the seeker isn't shown it yet...
    let responses = db::query!(
        "SELECT s.id, s.request_id, CASE WHEN s.status = 'declined' AND EXISTS (SELECT 1 FROM courtesy_messages m WHERE m.submission_id = s.id AND m.kind = 'not_progressing' AND m.status = 'scheduled') THEN 'under_review' ELSE s.status END AS status, GREATEST(s.updated_at, COALESCE(s.submitted_at, s.created_at),
                  COALESCE((SELECT max(m.sent_at) FROM courtesy_messages m WHERE m.submission_id = s.id AND m.status = 'sent'
                              AND m.kind IN ('in_progress', 'not_progressing')), s.created_at)) AS last_update_at,
                  EXISTS (SELECT 1 FROM reference_requests rr WHERE rr.submission_id = s.id) AS references_requested
         FROM submissions s WHERE s.candidate_account_id = {account}"
    )
        .select()
        .await?;
    let responded: HashSet<Uuid> = responses.iter().filter_map(|r| r.try_get("request_id").ok()).collect();
    let pricing = crate::domain::rfq::shared_with_candidate(account).await?;
    let invited = ids(
        db::query!("SELECT request_id FROM access_tokens WHERE recipient_email = {email} AND purpose = 'request_link'")
            .select()
            .await?,
        "request_id",
    );

    let mut accessible: HashSet<Uuid> = saved.iter().chain(&responded).chain(&invited).copied().collect();
    accessible.extend(matched.iter().filter_map(|r| r.try_get::<Uuid>("request_id").ok()));
    let accessible_list: Vec<Uuid> = accessible.iter().copied().collect();

    // Listed roles are discoverable only from organisations already engaged with this seeker...
    let rows = if accessible_list.is_empty() {
        Vec::new()
    } else {
        db::query!(
            "SELECT r.id, r.title, r.description, r.location, r.employment_type, r.work_arrangement, r.salary_min, r.salary_max,
                    r.salary_period, r.skills, r.status, r.listed, r.expires_at, r.created_at, o.name AS org_name
             FROM requests r JOIN organisations o ON o.id = r.org_id
             WHERE r.id IN ({...accessible_list})
                OR (r.listed AND r.org_id IN (SELECT org_id FROM requests WHERE id IN ({...accessible_list})))
             ORDER BY r.created_at DESC"
        )
        .select()
        .await?
    };

    let needle = query.q.as_deref().unwrap_or_default().trim().to_lowercase();
    let location = query.location.clone().unwrap_or_default();
    let employment = query.employment.clone().unwrap_or_default();
    let view = query.view.clone().unwrap_or_else(|| "all".into());
    let minimum: i64 = query.min_salary.as_deref().and_then(|s| s.parse().ok()).unwrap_or(0);
    let sort = query.sort.clone().unwrap_or_else(|| "recent".into());

    let rate_summaries = crate::domain::placements::contractor_summaries(account).await?;
    let mut locations: Vec<String> = Vec::new();
    let mut roles: Vec<Value> = Vec::new();
    for r in &rows {
        let id: Uuid = r.try_get("id")?;
        let skills = r.try_get::<db::Json<Vec<String>>>("skills")?.0;
        let role_location: Option<String> = r.try_get("location")?;
        if let Some(l) = &role_location
            && !locations.contains(l)
        {
            locations.push(l.clone());
        }
        let (min, max): (Option<i32>, Option<i32>) = (r.try_get("salary_min")?, r.try_get("salary_max")?);
        let org_name: String = r.try_get("org_name")?;
        let title: String = r.try_get("title")?;
        let description: Option<String> = r.try_get("description")?;
        let haystack = format!(
            "{title} {} {} {org_name} {}",
            description.as_deref().unwrap_or_default(),
            skills.join(" "),
            role_location.as_deref().unwrap_or_default()
        )
        .to_lowercase();
        let ceiling = i64::from(max.or(min).unwrap_or(0));
        let (is_saved, applied) = (saved.contains(&id), responded.contains(&id));
        let keep = (needle.is_empty() || haystack.contains(&needle))
            && (location.is_empty() || role_location.as_deref() == Some(location.as_str()))
            && (employment.is_empty()
                || r.try_get::<Option<String>>("employment_type")?.as_deref() == Some(employment.as_str()))
            && (minimum == 0 || ceiling >= minimum)
            && match view.as_str() {
                "applications" => applied,
                "saved" => is_saved && !applied,
                "available" => !is_saved && !applied,
                _ => true,
            };
        if !keep {
            continue;
        }
        let response = responses
            .iter()
            .find(|s| s.try_get::<Uuid>("request_id").ok() == Some(id));
        roles.push(json!({
            "id": id, "title": title, "description": description, "orgName": org_name, "location": role_location,
            "employmentType": r.try_get::<Option<String>>("employment_type")?,
            "workArrangement": r.try_get::<Option<String>>("work_arrangement")?,
            "salaryMin": min, "salaryMax": max, "salaryPeriod": r.try_get::<Option<String>>("salary_period")?,
            "skills": skills, "status": r.try_get::<String>("status")?,
            "expiresAt": r.try_get::<Option<Timestamp>>("expires_at")?, "createdAt": r.try_get::<Timestamp>("created_at")?,
            "saved": is_saved,
            "response": response.map(|s| {
                let id = s.try_get::<Uuid>("id").ok();
                json!({
                    "id": id, "status": s.try_get::<String>("status").ok(),
                    "lastUpdateAt": s.try_get::<Timestamp>("last_update_at").ok(),
                    "pricing": id.and_then(|id| pricing.get(&id)),
                    "referencesRequested": s.try_get::<bool>("references_requested").unwrap_or(false),
                })
            }),
            "rateSummary": response.and_then(|s| s.try_get::<Uuid>("id").ok()).and_then(|id| rate_summaries.get(&id)),
            "matchScore": matched.iter().find(|m| m.try_get::<Uuid>("request_id").ok() == Some(id)).and_then(|m| m.try_get::<i32>("match_score").ok()),
        }));
    }
    locations.sort();

    let salary = |v: &Value| v["salaryMax"].as_i64().or(v["salaryMin"].as_i64()).unwrap_or(0);
    let created = |v: &Value| v["createdAt"].as_str().unwrap_or_default().to_owned();
    match sort.as_str() {
        "oldest" => roles.sort_by_key(created),
        "title" => roles.sort_by(|a, b| a["title"].as_str().cmp(&b["title"].as_str())),
        "salary" => roles.sort_by_key(|v| std::cmp::Reverse(salary(v))),
        "closing" => roles.sort_by_key(|v| v["expiresAt"].as_str().map(str::to_owned).unwrap_or_else(|| "~".into())),
        _ => roles.sort_by_key(|v| std::cmp::Reverse(created(v))),
    }

    let drafts = db::query!(
        "SELECT r.title, o.name AS org_name, s.updated_at FROM submissions s JOIN requests r ON r.id = s.request_id
         JOIN organisations o ON o.id = r.org_id WHERE s.candidate_account_id = {account} AND s.status = 'started'
         ORDER BY s.updated_at DESC"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(json!({
            "title": r.try_get::<String>("title")?, "orgName": r.try_get::<String>("org_name")?,
            "updatedAt": r.try_get::<Timestamp>("updated_at")?,
        }))
    })
    .collect::<laravel::Result<Vec<_>>>()?;

    let subscription = db::query!(
        "SELECT enabled, skills, locations, employment_types, work_arrangements, minimum_salary
         FROM job_alert_subscriptions WHERE candidate_account_id = {account}"
    )
    .select_one()
    .await?;
    let profile = db::query!("SELECT skills, location FROM discovery_profiles WHERE candidate_account_id = {account}")
        .select_one()
        .await?;
    let list = |row: &Option<db::AnyRow>, column: &str| -> Option<Vec<String>> {
        row.as_ref()
            .and_then(|r| r.try_get::<db::Json<Vec<String>>>(column).ok())
            .map(|j| j.0)
    };
    let alerts = json!({
        "enabled": subscription.as_ref().and_then(|r| r.try_get::<bool>("enabled").ok()).unwrap_or(false),
        "skills": list(&subscription, "skills").or_else(|| list(&profile, "skills")).unwrap_or_default(),
        "locations": list(&subscription, "locations").unwrap_or_else(|| {
            profile.as_ref().and_then(|r| r.try_get::<Option<String>>("location").ok().flatten()).into_iter().collect()
        }),
        "employmentTypes": list(&subscription, "employment_types").unwrap_or_default(),
        "workArrangements": list(&subscription, "work_arrangements").unwrap_or_default(),
        "minimumSalary": subscription.as_ref().and_then(|r| r.try_get::<Option<i32>>("minimum_salary").ok().flatten()),
    });

    Ok(inertia::render(
        "seeker/Roles",
        props! {
            shell => shell::seeker(&ctx),
            roles => roles,
            drafts => drafts,
            alerts => alerts,
            locations => locations,
            filters => json!({
                "q": query.q.unwrap_or_default(), "location": location, "employment": employment,
                "view": view, "minSalary": query.min_salary.unwrap_or_default(), "sort": sort,
            }),
            representations => crate::domain::representation::for_candidate(&ctx, user.email_verified).await?,
            talentPool => crate::http::handlers::talent_pool::seeker_props(account).await?,
        },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct AlertSubscription {
    pub enabled: Option<String>,
    #[validate(max_length(3000))]
    pub skills: Option<String>,
    #[validate(max_length(1500))]
    pub locations: Option<String>,
    #[serde(default)]
    pub employment_types: Vec<String>,
    #[serde(default)]
    pub work_arrangements: Vec<String>,
    #[validate(min_value(0))]
    pub minimum_salary: Option<i32>,
}

pub async fn update_alerts(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<AlertSubscription>,
) -> laravel::Result<Redirect> {
    use crate::domain::job_alerts::{Subscription, comma_list, update_subscription};

    let (ctx, _) = guards::require_unlocked_candidate(Some(&user)).await?;
    update_subscription(
        &ctx,
        Subscription {
            enabled: form.enabled.is_some(),
            skills: comma_list(form.skills.as_deref().unwrap_or_default(), 30),
            locations: comma_list(form.locations.as_deref().unwrap_or_default(), 10),
            employment_types: form.employment_types,
            work_arrangements: form.work_arrangements,
            minimum_salary: form.minimum_salary,
        },
    )
    .await?;
    inertia::flash("toast", "Job alert preferences saved.")?;
    Ok(Redirect::back())
}
