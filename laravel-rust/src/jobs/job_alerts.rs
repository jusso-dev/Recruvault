//! Opt-in job-match alerts: a newly listed role against subscribed seekers, or a seeker's changed
//! preferences against listed roles. Capped at five alerts per seeker per day.

use laravel::db::{self, Json};
use laravel::queue::{Queueable, job};
use laravel::str::Uuid;
use laravel::time::{SignedDuration, Timestamp};

use crate::audit::{self, Entry};
use crate::domain::matching::{Preferences, Role, evaluate};
use crate::domain::tokens::app_url;
use crate::mail::{self, JobMatch, OrgSender};
use crate::models::{ActorType, JobAlertSubscription, Organisation};

const MAX_ALERTS_PER_DAY: i64 = 5;

#[derive(Queueable)]
pub struct NotifyMatchingSeekers {
    pub request_id: Uuid,
}

#[job(tries = 4, backoff = [30.seconds(), 2.minutes()], name = "job-alerts.role-listed")]
impl NotifyMatchingSeekers {
    async fn handle(self) -> laravel::Result<()> {
        for id in queue_matches(Some(self.request_id), None).await? {
            deliver(id).await?;
        }
        Ok(())
    }
}

#[derive(Queueable)]
pub struct MatchSubscription {
    pub candidate_account_id: Uuid,
}

#[job(tries = 4, backoff = [30.seconds(), 2.minutes()], name = "job-alerts.subscription-updated")]
impl MatchSubscription {
    async fn handle(self) -> laravel::Result<()> {
        for id in queue_matches(None, Some(self.candidate_account_id)).await? {
            deliver(id).await?;
        }
        Ok(())
    }
}

fn now() -> Timestamp {
    laravel::now().into()
}

pub async fn queue_matches(request_id: Option<Uuid>, candidate_account_id: Option<Uuid>) -> laravel::Result<Vec<Uuid>> {
    let at = now();
    let roles = db::query!(
        "SELECT r.id, r.org_id, r.skills, r.location, r.employment_type, r.work_arrangement, r.salary_min, r.salary_max,
                m.minimum_match_score
         FROM requests r JOIN recruiter_match_settings m ON m.org_id = r.org_id
         WHERE ({request_id}::uuid IS NULL OR r.id = {request_id})
           AND m.enabled AND r.listed AND r.status IN ('open', 'closing_soon') AND (r.expires_at IS NULL OR r.expires_at > {at})"
    )
    .select()
    .await?;

    let subscriptions = match candidate_account_id {
        Some(id) => {
            JobAlertSubscription::query()
                .filter(JobAlertSubscription::candidate_account_id.eq(id))
                .get()
                .await?
        }
        None => {
            JobAlertSubscription::query()
                .filter(JobAlertSubscription::enabled.eq(true))
                .get()
                .await?
        }
    };

    let day_ago = at.checked_sub(SignedDuration::from_hours(24)).unwrap_or(at);
    let mut queued = Vec::new();
    let mut recent: std::collections::HashMap<Uuid, i64> = Default::default();

    for role in &roles {
        let skills: Json<Vec<String>> = role.try_get("skills")?;
        let (location, employment_type, work_arrangement): (Option<String>, Option<String>, Option<String>) = (
            role.try_get("location")?,
            role.try_get("employment_type")?,
            role.try_get("work_arrangement")?,
        );
        let matchable = Role {
            skills: &skills.0,
            location: location.as_deref(),
            employment_type: employment_type.as_deref(),
            work_arrangement: work_arrangement.as_deref(),
            salary_min: role.try_get("salary_min")?,
            salary_max: role.try_get("salary_max")?,
        };
        let (role_id, org_id, minimum): (Uuid, Uuid, i32) = (
            role.try_get("id")?,
            role.try_get("org_id")?,
            role.try_get("minimum_match_score")?,
        );

        for sub in subscriptions.iter().filter(|s| s.enabled) {
            let candidate = sub.candidate_account_id;
            let count = match recent.get(&candidate) {
                Some(count) => *count,
                None => db::query!(
                    "SELECT count(*) FROM job_match_notifications
                     WHERE candidate_account_id = {candidate} AND status IN ('queued', 'sent') AND created_at >= {day_ago}"
                )
                .scalar::<i64>()
                .await?
                .unwrap_or(0),
            };
            recent.insert(candidate, count);
            if count >= MAX_ALERTS_PER_DAY {
                continue;
            }

            let prefs = Preferences {
                skills: &sub.skills.0,
                locations: &sub.locations.0,
                employment_types: &sub.employment_types.0,
                work_arrangements: &sub.work_arrangements.0,
                minimum_salary: sub.minimum_salary,
            };
            let result = evaluate(&matchable, &prefs, minimum);
            if !result.matches {
                continue;
            }

            let (score, matched) = (result.score, Json(result.matched_skills));
            let inserted: Option<Uuid> = db::query!(
                "INSERT INTO job_match_notifications (org_id, request_id, candidate_account_id, match_score, matched_skills)
                 VALUES ({org_id}, {role_id}, {candidate}, {score}, {matched}) ON CONFLICT DO NOTHING RETURNING id"
            )
            .scalar()
            .await?;
            if let Some(id) = inserted {
                queued.push(id);
                recent.insert(candidate, count + 1);
            }
        }
    }

    Ok(queued)
}

pub async fn deliver(notification_id: Uuid) -> laravel::Result<&'static str> {
    let at = now();
    let Some(row) = db::query!(
        "SELECT n.status, n.match_score, n.matched_skills, n.org_id, u.email, r.id AS request_id, r.title, r.location,
                (m.enabled AND s.enabled AND r.listed AND r.status IN ('open', 'closing_soon') AND (r.expires_at IS NULL OR r.expires_at > {at})) AS eligible
         FROM job_match_notifications n
         JOIN requests r ON r.id = n.request_id
         JOIN recruiter_match_settings m ON m.org_id = n.org_id
         JOIN job_alert_subscriptions s ON s.candidate_account_id = n.candidate_account_id
         JOIN candidate_accounts c ON c.id = n.candidate_account_id
         JOIN \"user\" u ON u.id = c.user_id
         WHERE n.id = {notification_id}"
    )
    .select_one()
    .await?
    else {
        return Ok("missing");
    };

    if row.try_get::<String>("status")? == "sent" {
        return Ok("already_sent");
    }
    if !row.try_get::<bool>("eligible")? {
        db::query!(
            "UPDATE job_match_notifications SET status = 'skipped', updated_at = {at} WHERE id = {notification_id}"
        )
        .update()
        .await?;
        return Ok("skipped");
    }

    let org = Organisation::find(row.try_get::<Uuid>("org_id")?)
        .await?
        .ok_or_else(|| laravel::Error::msg("Organisation missing."))?;
    let (email, title, location): (String, String, Option<String>) =
        (row.try_get("email")?, row.try_get("title")?, row.try_get("location")?);
    let skills: Json<Vec<String>> = row.try_get("matched_skills")?;
    let roles_url = app_url("/roles");
    let message = mail::job_match_alert(
        &email,
        &OrgSender::of(&org),
        JobMatch {
            request_title: &title,
            location: location.as_deref(),
            match_score: row.try_get("match_score")?,
            matched_skills: &skills.0,
            roles_url: &roles_url,
        },
    );

    match mail::send(message).await {
        Ok(message_id) => {
            db::query!(
                "UPDATE job_match_notifications SET status = 'sent', provider_message_id = {message_id}, sent_at = {at}, updated_at = {at} WHERE id = {notification_id}"
            )
            .update()
            .await?;
            let request_id: Uuid = row.try_get("request_id")?;
            audit::record(
                Entry::new(
                    ActorType::System,
                    None,
                    "job_match.notification_sent",
                    "request",
                    Some(&request_id.to_string()),
                )
                .org(org.id),
            )
            .await?;
            Ok("sent")
        }
        Err(error) => {
            db::query!(
                "UPDATE job_match_notifications SET status = 'failed', updated_at = {at} WHERE id = {notification_id}"
            )
            .update()
            .await?;
            Err(error)
        }
    }
}
