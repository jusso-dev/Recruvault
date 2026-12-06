//! The recruiter pipeline report: counts and ages over the caller's roles, with the same fields
//! and definitions the TypeScript `/api/v1/reports/recruiter` returned.

use std::collections::{BTreeMap, HashMap, HashSet};

use laravel::db;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::{Value, json};

use crate::access::guards::OrgContext;
use crate::access::rbac::Permission;

const DAY_MS: i64 = 86_400_000;
const ACTIVE_ROLE: [&str; 2] = ["open", "closing_soon"];
const NEEDS_RECRUITER: [&str; 2] = ["received", "follow_up"];
const CLOSED: [&str; 3] = ["placed", "declined", "withdrawn"];

fn stage_rank(status: &str) -> i32 {
    match status {
        "received" => 1,
        "under_review" | "follow_up" => 2,
        "shortlisted" => 3,
        "interview" => 4,
        "offer" => 5,
        "accepted" => 6,
        "placed" => 7,
        "declined" | "withdrawn" => -1,
        _ => 0,
    }
}

fn ms(t: Timestamp) -> i64 {
    t.as_millisecond()
}

fn iso(at: i64) -> String {
    Timestamp::from_millisecond(at)
        .map(|t| t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_default()
}

fn one_decimal(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

pub struct Role {
    pub id: Uuid,
    pub title: String,
    pub status: String,
    pub location: Option<String>,
    pub expires_at: Option<i64>,
    pub created_at: i64,
}

pub struct Submission {
    pub request_id: Uuid,
    pub candidate_account_id: Option<Uuid>,
    pub status: String,
    pub submitted_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Submission {
    fn applied_at(&self) -> i64 {
        self.submitted_at.unwrap_or(self.created_at)
    }

    fn completed(&self) -> bool {
        self.status != "started"
    }
}

pub struct Invitation {
    pub id: Uuid,
    pub request_id: Uuid,
    pub expires_at: i64,
    pub revoked: bool,
    pub consumed: bool,
    pub submission_status: Option<String>,
}

pub struct Alert {
    pub request_id: Uuid,
    pub candidate_account_id: Uuid,
    pub status: String,
    pub sent_at: Option<i64>,
    pub created_at: i64,
}

pub struct Data {
    pub org_name: String,
    pub roles: Vec<Role>,
    pub submissions: Vec<Submission>,
    pub invitations: Vec<Invitation>,
    pub alerts: Vec<Alert>,
}

/// Recruiters report on the roles they created, as on the dashboard.
pub async fn load(ctx: &OrgContext) -> laravel::Result<Data> {
    let (org, user, all) = (ctx.org_id, &ctx.user_id, ctx.can(Permission::SubmissionsViewAll));
    let ts = |r: &db::AnyRow, c: &str| r.try_get::<Timestamp>(c).map(ms);
    let opt = |r: &db::AnyRow, c: &str| r.try_get::<Option<Timestamp>>(c).map(|t| t.map(ms));

    let roles = db::query!(
        "SELECT id, title, status, location, expires_at, created_at FROM requests
         WHERE org_id = {org} AND ({all} OR created_by = {user})"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(Role {
            id: r.try_get("id")?,
            title: r.try_get("title")?,
            status: r.try_get("status")?,
            location: r.try_get("location")?,
            expires_at: opt(r, "expires_at")?,
            created_at: ts(r, "created_at")?,
        })
    })
    .collect::<laravel::Result<Vec<_>>>()?;

    let submissions = db::query!(
        "SELECT s.request_id, s.candidate_account_id, s.status, s.submitted_at, s.created_at, s.updated_at
         FROM submissions s JOIN requests r ON r.id = s.request_id
         WHERE r.org_id = {org} AND ({all} OR r.created_by = {user})"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(Submission {
            request_id: r.try_get("request_id")?,
            candidate_account_id: r.try_get("candidate_account_id")?,
            status: r.try_get("status")?,
            submitted_at: opt(r, "submitted_at")?,
            created_at: ts(r, "created_at")?,
            updated_at: ts(r, "updated_at")?,
        })
    })
    .collect::<laravel::Result<Vec<_>>>()?;

    let invitations = db::query!(
        "SELECT t.id, t.request_id, t.expires_at, t.revoked_at, t.consumed_at, s.status AS submission_status
         FROM access_tokens t JOIN requests r ON r.id = t.request_id
         LEFT JOIN submissions s ON s.access_token_id = t.id
         WHERE r.org_id = {org} AND ({all} OR r.created_by = {user}) AND t.purpose = 'request_link'"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(Invitation {
            id: r.try_get("id")?,
            request_id: r.try_get("request_id")?,
            expires_at: ts(r, "expires_at")?,
            revoked: opt(r, "revoked_at")?.is_some(),
            consumed: opt(r, "consumed_at")?.is_some(),
            submission_status: r.try_get("submission_status")?,
        })
    })
    .collect::<laravel::Result<Vec<_>>>()?;

    let alerts = db::query!(
        "SELECT n.request_id, n.candidate_account_id, n.status, n.sent_at, n.created_at
         FROM job_match_notifications n JOIN requests r ON r.id = n.request_id
         WHERE n.org_id = {org} AND r.org_id = {org} AND ({all} OR r.created_by = {user})"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(Alert {
            request_id: r.try_get("request_id")?,
            candidate_account_id: r.try_get("candidate_account_id")?,
            status: r.try_get("status")?,
            sent_at: opt(r, "sent_at")?,
            created_at: ts(r, "created_at")?,
        })
    })
    .collect::<laravel::Result<Vec<_>>>()?;

    Ok(Data {
        org_name: ctx.org_name.clone(),
        roles,
        submissions,
        invitations,
        alerts,
    })
}

fn month_start(now: Timestamp, months_back: i32) -> i64 {
    let (year, month): (i32, i32) = (
        now.strftime("%Y").to_string().parse().unwrap_or(1970),
        now.strftime("%m").to_string().parse().unwrap_or(1),
    );
    let index = year * 12 + (month - 1) - months_back;
    let at = format!(
        "{:04}-{:02}-01T00:00:00Z",
        index.div_euclid(12),
        index.rem_euclid(12) + 1
    );
    at.parse::<Timestamp>().map(ms).unwrap_or(0)
}

struct RoleLine<'a> {
    role: &'a Role,
    is_active: bool,
    is_filled: bool,
    total: usize,
    previous_month: usize,
    stalled: usize,
    needs_recruiter: usize,
    awaiting_info: usize,
    highest: Option<&'a str>,
    last_application: Option<i64>,
    days_since_last: Option<i64>,
    stage_counts: BTreeMap<&'a str, usize>,
    json: Value,
}

pub fn build(data: &Data, now: Timestamp) -> Value {
    let at = ms(now);
    let (previous_month, current_month) = (month_start(now, 1), month_start(now, 0));
    let (next_week, week_ago, fortnight_ago, month_ago) =
        (at + 7 * DAY_MS, at - 7 * DAY_MS, at - 14 * DAY_MS, at - 30 * DAY_MS);

    let role_ids: HashSet<Uuid> = data.roles.iter().map(|r| r.id).collect();
    let visible: Vec<&Submission> = data
        .submissions
        .iter()
        .filter(|s| role_ids.contains(&s.request_id))
        .collect();
    let mut by_role: HashMap<Uuid, Vec<&Submission>> = HashMap::new();
    for s in &visible {
        by_role.entry(s.request_id).or_default().push(s);
    }

    let mut seen = HashSet::new();
    let pending: Vec<&Invitation> = data
        .invitations
        .iter()
        .filter(|i| {
            !i.revoked
                && !i.consumed
                && i.expires_at > at
                && i.submission_status.as_deref().is_none_or(|s| s == "started")
        })
        .filter(|i| seen.insert(i.id))
        .collect();

    let lines: Vec<RoleLine> = data
        .roles
        .iter()
        .map(|role| {
            let subs = by_role.get(&role.id).map(Vec::as_slice).unwrap_or_default();
            let mut stage_counts: BTreeMap<&str, usize> = BTreeMap::new();
            for s in subs {
                *stage_counts.entry(s.status.as_str()).or_default() += 1;
            }
            let completed: Vec<&&Submission> = subs.iter().filter(|s| s.completed()).collect();
            let last_application = completed.iter().map(|s| s.applied_at()).max();
            let previous = completed
                .iter()
                .filter(|s| (previous_month..current_month).contains(&s.applied_at()))
                .count();
            let last_30 = completed.iter().filter(|s| s.applied_at() >= month_ago).count();
            let age_days = ((at - role.created_at) as f64 / DAY_MS as f64).max(1.0);
            let stalled = subs
                .iter()
                .filter(|s| !CLOSED.contains(&s.status.as_str()) && s.updated_at < week_ago)
                .count();
            let highest = subs.iter().map(|s| s.status.as_str()).max_by_key(|s| stage_rank(s));
            let needs_recruiter = subs
                .iter()
                .filter(|s| NEEDS_RECRUITER.contains(&s.status.as_str()))
                .count();
            let awaiting_info = pending.iter().filter(|i| i.request_id == role.id).count();
            let days_since_last = last_application.map(|t| (at - t).div_euclid(DAY_MS));
            let is_active = ACTIVE_ROLE.contains(&role.status.as_str());
            let is_filled = subs.iter().any(|s| s.status == "placed");

            let json = json!({
                "roleId": role.id,
                "title": role.title,
                "location": role.location,
                "status": role.status,
                "expiresAt": role.expires_at.map(iso),
                "isActive": is_active,
                "isFilled": is_filled,
                "totalApplications": completed.len(),
                "applicationsPreviousMonth": previous,
                "applicationsLast30Days": last_30,
                "applicationsPerWeekSinceCreated": one_decimal(completed.len() as f64 / (age_days / 7.0).max(1.0)),
                "daysOpen": age_days.floor() as i64,
                "daysSinceLastApplication": days_since_last,
                "stalledCandidates": stalled,
                "awaitingRecruiterAction": needs_recruiter,
                "awaitingCandidateInformation": awaiting_info,
                "highestPipelineStage": highest,
                "lastApplicationAt": last_application.map(iso),
                "stageCounts": stage_counts,
            });
            RoleLine {
                role,
                is_active,
                is_filled,
                total: completed.len(),
                previous_month: previous,
                stalled,
                needs_recruiter,
                awaiting_info,
                highest,
                last_application,
                days_since_last,
                stage_counts,
                json,
            }
        })
        .collect();

    let active: Vec<&RoleLine> = lines.iter().filter(|l| l.is_active).collect();
    let unfilled: Vec<&RoleLine> = active.iter().copied().filter(|l| !l.is_filled).collect();
    let outstanding: Vec<Value> = unfilled
        .iter()
        .filter(|l| l.previous_month > 0)
        .map(|l| l.json.clone())
        .collect();

    let mut in_progress: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    for s in visible
        .iter()
        .filter(|s| s.status != "started" && !CLOSED.contains(&s.status.as_str()))
    {
        in_progress
            .entry(s.status.as_str())
            .or_default()
            .push(((at - s.updated_at) as f64 / DAY_MS as f64).max(0.0));
    }
    let stage_aging: Vec<Value> = in_progress
        .iter()
        .map(|(status, ages)| {
            json!({
                "status": status,
                "count": ages.len(),
                "averageDaysInCurrentStage": one_decimal(ages.iter().sum::<f64>() / ages.len().max(1) as f64),
                "oldestDaysInCurrentStage": one_decimal(ages.iter().copied().fold(0.0, f64::max)),
                "staleOverSevenDays": ages.iter().filter(|a| **a >= 7.0).count(),
            })
        })
        .collect();

    let completed = || visible.iter().filter(|s| s.completed());
    let last_7 = completed().filter(|s| s.applied_at() >= week_ago).count();
    let last_30 = completed().filter(|s| s.applied_at() >= month_ago).count();
    let count_status = |statuses: &[&str]| visible.iter().filter(|s| statuses.contains(&s.status.as_str())).count();

    let sent: Vec<&Alert> = data.alerts.iter().filter(|a| a.status == "sent").collect();
    let applied_after_alert = sent
        .iter()
        .filter(|a| {
            visible.iter().any(|s| {
                s.request_id == a.request_id
                    && s.candidate_account_id == Some(a.candidate_account_id)
                    && s.completed()
                    && s.applied_at() >= a.sent_at.unwrap_or(a.created_at)
            })
        })
        .count();
    let alerts_with = |status: &str| data.alerts.iter().filter(|a| a.status == status).count();
    let roles_notified: HashSet<Uuid> = sent.iter().map(|a| a.request_id).collect();

    let mut priorities: Vec<(u8, Value)> = Vec::new();
    let plural = |n: usize, one: &str, many: &str| if n == 1 { one.to_owned() } else { many.to_owned() };
    for l in &unfilled {
        let (id, title) = (l.role.id, &l.role.title);
        if let Some(expiry) = l.role.expires_at.filter(|e| (at..=next_week).contains(e)) {
            priorities.push((
                0,
                json!({
                    "severity": "urgent", "type": "role_closing", "title": format!("{title} is closing soon"),
                    "detail": format!("{} applications; highest stage is {}.", l.total, l.highest.unwrap_or("none")),
                    "roleId": id, "dueAt": iso(expiry), "count": l.total,
                }),
            ));
        }
        if l.needs_recruiter > 0 {
            let n = l.needs_recruiter;
            priorities.push((
                1,
                json!({
                    "severity": "high", "type": "candidate_review", "title": format!("Review candidates for {title}"),
                    "detail": format!("{n} candidate{} received or awaiting follow-up.", plural(n, "", "s")),
                    "roleId": id, "count": n,
                }),
            ));
        }
        if l.stalled > 0 {
            let n = l.stalled;
            priorities.push((1, json!({
                "severity": "high", "type": "candidate_stalled", "title": format!("Unblock stalled candidates for {title}"),
                "detail": format!("{n} active candidate{} remained in the same stage for more than seven days.", plural(n, " has", "s have")),
                "roleId": id, "count": n,
            })));
        }
        let offers = l.stage_counts.get("offer").unwrap_or(&0) + l.stage_counts.get("accepted").unwrap_or(&0);
        if offers > 0 {
            priorities.push((1, json!({
                "severity": "high", "type": "offer_progression", "title": format!("Progress offer-stage candidates for {title}"),
                "detail": format!("{offers} candidate{} at offer or accepted stage but not yet placed.", plural(offers, " is", "s are")),
                "roleId": id, "count": offers,
            })));
        }
        if l.awaiting_info > 0 {
            let n = l.awaiting_info;
            priorities.push((2, json!({
                "severity": "medium", "type": "candidate_information", "title": format!("Follow up outstanding information for {title}"),
                "detail": format!("{n} active invitation{} not produced a completed response.", plural(n, " has", "s have")),
                "roleId": id, "count": n,
            })));
        }
        if l.last_application.is_none_or(|t| t < fortnight_ago) {
            priorities.push((
                2,
                json!({
                    "severity": "medium", "type": "pipeline_stale", "title": format!("Refresh sourcing for {title}"),
                    "detail": "No completed application has been received in the last 14 days.", "roleId": id,
                }),
            ));
        }
    }
    priorities.sort_by_key(|(rank, _)| *rank);

    json!({
        "generatedAt": iso(at),
        "organisation": { "name": data.org_name },
        "periods": {
            "previousCalendarMonth": { "from": iso(previous_month), "toExclusive": iso(current_month) },
            "priorityHorizon": { "from": iso(at), "to": iso(next_week) },
        },
        "summary": {
            "activeRoles": active.len(),
            "unfilledActiveRoles": unfilled.len(),
            "totalApplications": completed().count(),
            "applicationsPreviousCalendarMonth": lines.iter().map(|l| l.previous_month).sum::<usize>(),
            "rolesAppliedToPreviousMonthStillUnfilled": outstanding.len(),
            "jobSeekersAwaitingInformation": pending.len(),
            "candidatesNeedingRecruiterAction": count_status(&NEEDS_RECRUITER),
            "stalledCandidatesOverSevenDays": lines.iter().map(|l| l.stalled).sum::<usize>(),
            "applicationsLastSevenDays": last_7,
            "applicationsLast30Days": last_30,
            "interviewsInPipeline": count_status(&["interview"]),
            "offersAwaitingOutcome": count_status(&["offer", "accepted"]),
            "placements": count_status(&["placed"]),
            "matchedRoleAlertsSent": sent.len(),
            "applicationsAfterMatchedRoleAlert": applied_after_alert,
        },
        "pipelineHealth": {
            "stageAging": stage_aging,
            "applicationVelocity": {
                "lastSevenDays": last_7,
                "last30Days": last_30,
                "averagePerActiveRoleLast30Days": one_decimal(last_30 as f64 / active.len().max(1) as f64),
                "activeRolesWithoutApplicationsIn14Days": active.iter().filter(|l| l.days_since_last.is_none_or(|d| d >= 14)).count(),
            },
            "currentStageDistribution": in_progress.iter().map(|(k, v)| (k.to_string(), json!(v.len()))).collect::<serde_json::Map<_, _>>(),
        },
        "matchedRoleAlerts": {
            "sent": sent.len(),
            "queued": alerts_with("queued"),
            "failed": alerts_with("failed"),
            "skipped": alerts_with("skipped"),
            "rolesNotified": roles_notified.len(),
            "applicationsObservedAfterAlert": applied_after_alert,
            "observedApplicationRate": if sent.is_empty() { 0.0 } else { one_decimal(applied_after_alert as f64 / sent.len() as f64 * 100.0) },
        },
        "previousMonthOutstandingRoles": outstanding,
        "awaitingInformationByRole": active.iter().filter(|l| l.awaiting_info > 0).map(|l| json!({
            "roleId": l.role.id, "title": l.role.title, "count": l.awaiting_info,
        })).collect::<Vec<_>>(),
        "priorities": priorities.into_iter().map(|(_, p)| p).collect::<Vec<_>>(),
        "rolePipeline": lines.iter().map(|l| l.json.clone()).collect::<Vec<_>>(),
        "definitions": {
            "jobSeekersAwaitingInformation": "Unexpired, unrevoked invitations that have not produced a completed response.",
            "candidatesNeedingRecruiterAction": "Applications in received or follow-up status.",
            "rolesAppliedToPreviousMonthStillUnfilled": "Active roles with at least one completed application during the previous calendar month and no placed candidate.",
            "stalledCandidatesOverSevenDays": "Active applications whose current stage has not changed for at least seven days. Current-stage age uses the submission's last status update.",
            "applicationVelocity": "Completed applications received during rolling 7-day and 30-day windows. This is volume, not source attribution.",
            "applicationsObservedAfterAlert": "A completed application for the same job seeker and role after a matched-role email was sent. This is an observed association, not proof that the email caused the application.",
        },
    })
}

/// Talent pool rediscovery figures, reported beside matched-role alerts.
pub fn add_talent_pool(report: &mut Value, pool: &crate::domain::talent_pool::Metrics) {
    report["summary"]["talentPoolSize"] = json!(pool.pool_size);
    report["summary"]["invitesFromTalentPool"] = json!(pool.invites_sent);
    report["talentPool"] = json!({
        "poolSize": pool.pool_size,
        "suggestionsShown": pool.suggestions_shown,
        "invitesSent": pool.invites_sent,
        "invitesApplied": pool.invites_applied,
        "observedApplicationRate": if pool.invites_sent == 0 { 0.0 } else { one_decimal(pool.invites_applied as f64 / pool.invites_sent as f64 * 100.0) },
    });
    report["definitions"]["talentPool"] = json!(
        "Pool size counts past applicants with a current opt-in to be considered for future roles. Suggestions shown, invites sent and invites applied cover your visible roles. An invite counts as applied when its secure link produced a completed application."
    );
}

/// Adds the courtesy guarantee's view to a built report: candidates owed a response and
/// reviewers holding things up, with business-day ages.
pub fn add_courtesy(report: &mut Value, courtesy: &crate::domain::courtesy::Overview) {
    report["summary"]["candidatesOwedResponse"] = json!(courtesy.owed.len());
    report["summary"]["reviewersOverdue"] = json!(courtesy.waiting.iter().filter(|w| w.overdue).count());
    report["courtesy"] = json!({
        "guaranteeEnabled": courtesy.guarantee_enabled,
        "candidateDeadlineBusinessDays": courtesy.candidate_deadline_days,
        "reviewerDeadlineBusinessDays": courtesy.reviewer_deadline_days,
        "candidatesOwedResponse": courtesy.owed,
        "waitingOnReviewers": courtesy.waiting,
    });
    report["definitions"]["candidatesOwedResponse"] = json!(
        "Submitted applications with no stage change for at least the candidate deadline in business days (weekends excluded, public holidays not), and no courtesy update sent since, or any such application while the guarantee is off."
    );
    report["definitions"]["waitingOnReviewers"] = json!(
        "Applications shared with a reviewer who has neither opened them nor recorded a recommendation. Ages are in business days since sharing."
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> i64 {
        ms(s.parse().unwrap())
    }

    #[test]
    fn summarises_a_pipeline() {
        let now: Timestamp = "2026-03-15T12:00:00Z".parse().unwrap();
        let (role_id, seeker) = (Uuid::from_u128(1), Uuid::from_u128(9));
        let sub = |status: &str, applied: &str, updated: &str| Submission {
            request_id: role_id,
            candidate_account_id: Some(seeker),
            status: status.into(),
            submitted_at: Some(at(applied)),
            created_at: at(applied),
            updated_at: at(updated),
        };
        let data = Data {
            org_name: "Acme".into(),
            roles: vec![Role {
                id: role_id,
                title: "Engineer".into(),
                status: "open".into(),
                location: None,
                expires_at: Some(at("2026-03-18T00:00:00Z")),
                created_at: at("2026-01-01T00:00:00Z"),
            }],
            submissions: vec![
                sub("received", "2026-02-10T00:00:00Z", "2026-02-10T00:00:00Z"),
                sub("interview", "2026-03-14T00:00:00Z", "2026-03-14T00:00:00Z"),
                sub("started", "2026-03-14T00:00:00Z", "2026-03-14T00:00:00Z"),
            ],
            invitations: vec![],
            alerts: vec![Alert {
                request_id: role_id,
                candidate_account_id: seeker,
                status: "sent".into(),
                sent_at: Some(at("2026-03-01T00:00:00Z")),
                created_at: at("2026-03-01T00:00:00Z"),
            }],
        };

        let report = build(&data, now);
        assert_eq!(
            report["periods"]["previousCalendarMonth"]["from"],
            "2026-02-01T00:00:00.000Z"
        );
        assert_eq!(report["summary"]["totalApplications"], 2);
        assert_eq!(report["summary"]["applicationsPreviousCalendarMonth"], 1);
        assert_eq!(report["summary"]["rolesAppliedToPreviousMonthStillUnfilled"], 1);
        assert_eq!(report["summary"]["stalledCandidatesOverSevenDays"], 1);
        assert_eq!(report["summary"]["applicationsAfterMatchedRoleAlert"], 1);
        assert_eq!(report["rolePipeline"][0]["highestPipelineStage"], "interview");
        assert_eq!(report["priorities"][0]["type"], "role_closing");
        assert_eq!(
            month_start("2026-01-20T00:00:00Z".parse().unwrap(), 1),
            at("2025-12-01T00:00:00Z")
        );
    }
}
