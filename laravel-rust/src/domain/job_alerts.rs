//! Turning matched-role alerts on and off: an organisation's automation setting and a job
//! seeker's subscription. Enabling either queues matching after the change commits.

use laravel::db::{self, Json};
use laravel::time::Timestamp;

use crate::access::guards::{CandidateContext, OrgContext};
use crate::audit::{self, Entry};
use crate::domain::fields::{EMPLOYMENT_TYPES, WORK_ARRANGEMENTS};
use crate::http::RequestMeta;
use crate::jobs::{MatchSubscription, NotifyMatchingSeekers};
use crate::models::ActorType;

fn invalid(message: &str) -> laravel::Error {
    laravel::abort_with(422, message)
}

/// Enabling re-evaluates every listed, open role.
pub async fn update_recruiter_settings(ctx: &OrgContext, enabled: bool, minimum_score: i32) -> laravel::Result<()> {
    if !(1..=100).contains(&minimum_score) {
        return Err(invalid("Choose a minimum match score between 1% and 100%."));
    }
    let (org, by, at): (_, _, Timestamp) = (ctx.org_id, &ctx.user_id, laravel::now().into());
    db::transaction(async |_| {
        db::query!(
            "INSERT INTO recruiter_match_settings (org_id, enabled, minimum_match_score, updated_by, updated_at)
             VALUES ({org}, {enabled}, {minimum_score}, {by}, {at})
             ON CONFLICT (org_id) DO UPDATE SET enabled = EXCLUDED.enabled, minimum_match_score = EXCLUDED.minimum_match_score,
               updated_by = EXCLUDED.updated_by, updated_at = EXCLUDED.updated_at"
        )
        .insert()
        .await?;
        if enabled {
            let listed: Vec<laravel::str::Uuid> = db::query!(
                "SELECT id FROM requests WHERE org_id = {org} AND listed = true AND status IN ('open', 'closing_soon')"
            )
            .select()
            .await?
            .iter()
            .filter_map(|r| r.try_get("id").ok())
            .collect();
            for request_id in listed {
                NotifyMatchingSeekers { request_id }.dispatch().await?;
            }
        }
        Ok(())
    })
    .await?;

    let action = if enabled {
        "job_match.recruiter_enabled"
    } else {
        "job_match.recruiter_disabled"
    };
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            action,
            "organisation",
            Some(&org.to_string()),
        )
        .org(org)
        .meta(&RequestMeta::current()),
    )
    .await
}

pub struct Subscription {
    pub enabled: bool,
    pub skills: Vec<String>,
    pub locations: Vec<String>,
    pub employment_types: Vec<String>,
    pub work_arrangements: Vec<String>,
    pub minimum_salary: Option<i32>,
}

/// Splits a comma-separated list, trimming, dropping blanks and exact duplicates, keeping order.
pub fn comma_list(raw: &str, limit: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if !out.iter().any(|existing| existing == item) {
            out.push(item.to_owned());
        }
    }
    out.truncate(limit);
    out
}

pub async fn update_subscription(ctx: &CandidateContext, input: Subscription) -> laravel::Result<()> {
    if input.enabled && input.skills.is_empty() {
        return Err(invalid("Add at least one skill or interest before enabling alerts."));
    }
    if input.skills.iter().any(|s| s.chars().count() > 80) || input.locations.iter().any(|l| l.chars().count() > 120) {
        return Err(invalid(
            "Keep skills under 80 characters and locations under 120 characters.",
        ));
    }
    if input
        .employment_types
        .iter()
        .any(|v| !EMPLOYMENT_TYPES.contains(&v.as_str()))
    {
        return Err(invalid("Choose a supported employment type."));
    }
    if input
        .work_arrangements
        .iter()
        .any(|v| !WORK_ARRANGEMENTS.contains(&v.as_str()))
    {
        return Err(invalid("Choose a supported work arrangement."));
    }
    if input.minimum_salary.is_some_and(|s| s < 0) {
        return Err(invalid("Minimum salary or rate must be a whole positive number."));
    }

    let account = ctx.candidate_account_id;
    let at: Timestamp = laravel::now().into();
    let (enabled, salary) = (input.enabled, input.minimum_salary);
    let (skills, locations, types, arrangements) = (
        Json(input.skills),
        Json(input.locations),
        Json(input.employment_types),
        Json(input.work_arrangements),
    );
    db::transaction(async |_| {
        db::query!(
            "INSERT INTO job_alert_subscriptions (candidate_account_id, enabled, skills, locations, employment_types, work_arrangements, minimum_salary, updated_at)
             VALUES ({account}, {enabled}, {skills}, {locations}, {types}, {arrangements}, {salary}, {at})
             ON CONFLICT (candidate_account_id) DO UPDATE SET enabled = EXCLUDED.enabled, skills = EXCLUDED.skills,
               locations = EXCLUDED.locations, employment_types = EXCLUDED.employment_types,
               work_arrangements = EXCLUDED.work_arrangements, minimum_salary = EXCLUDED.minimum_salary, updated_at = EXCLUDED.updated_at"
        )
        .insert()
        .await?;
        if enabled {
            MatchSubscription { candidate_account_id: account }.dispatch().await?;
        }
        Ok(())
    })
    .await?;

    let action = if enabled {
        "job_alert.subscription_enabled"
    } else {
        "job_alert.subscription_disabled"
    };
    audit::record(
        Entry::new(
            ActorType::Candidate,
            Some(&ctx.user_id),
            action,
            "candidate_account",
            Some(&account.to_string()),
        )
        .meta(&RequestMeta::current()),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::comma_list;

    #[test]
    fn comma_lists_trim_dedupe_and_cap() {
        assert_eq!(
            comma_list(" Rust, Rust ,, Azure, rust ", 30),
            vec!["Rust", "Azure", "rust"]
        );
        assert_eq!(comma_list("a,b,c", 2), vec!["a", "b"]);
    }
}
