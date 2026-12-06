//! The register of every automated process in Recruvault that uses personal information, for
//! Australian Privacy Principles 1.7–1.9 (in force from 10 December 2026).
//!
//! **Adding automation? Register it here.** Any new queued job, scheduled task, scoring, ranking,
//! filtering or matching logic that reads personal information needs a [`SystemProcess`] in
//! [`REGISTRY`], or, when it decides nothing about a person (delivery, housekeeping), a line in
//! [`NOT_DECISIONS`] saying why. `tests/automation_register.rs` fails until one of those exists
//! for every job name, schedule name, and public matching function. Bump [`REGISTRY_VERSION`]
//! whenever an entry's wording or classification changes, because generated disclosures record
//! the version they were built from.

use laravel::db;
use laravel::str::Uuid;
use serde::Serialize;

use crate::models::DecisionType;

pub const REGISTRY_VERSION: &str = "2026-12-07.2";

/// The organisation settings a process's `enabled` test reads. Load once per request with
/// [`OrgAutomation::load`]; add a field here when a new process depends on another setting.
#[derive(Clone, Debug, Default)]
pub struct OrgAutomation {
    pub matched_alerts: bool,
    pub minimum_match_score: i32,
    pub retention_days: i32,
}

impl OrgAutomation {
    pub async fn load(org_id: Uuid) -> laravel::Result<Self> {
        let row = db::query!(
            "SELECT o.retention_days, coalesce(m.enabled, false) AS matched_alerts, coalesce(m.minimum_match_score, 50) AS minimum_match_score
             FROM organisations o LEFT JOIN recruiter_match_settings m ON m.org_id = o.id WHERE o.id = {org_id}"
        )
        .select_one()
        .await?;
        let Some(row) = row else {
            return Ok(Self::default());
        };
        Ok(Self {
            matched_alerts: row.try_get("matched_alerts")?,
            minimum_match_score: row.try_get("minimum_match_score")?,
            retention_days: row.try_get("retention_days")?,
        })
    }
}

pub struct SystemProcess {
    pub key: &'static str,
    pub name: &'static str,
    pub what_it_does: &'static str,
    pub personal_information: &'static [&'static str],
    pub decision_type: DecisionType,
    /// Why the process has this classification, in plain words.
    pub decision_reason: &'static str,
    pub human_oversight: &'static str,
    pub opt_out: &'static str,
    /// The code this entry covers: `job:<queue name>`, `schedule:<task name>`, or
    /// `fn:<module>::<function>`. The completeness test matches these.
    pub sources: &'static [&'static str],
    pub enabled: fn(&OrgAutomation) -> bool,
}

fn always(_: &OrgAutomation) -> bool {
    true
}

fn matched_alerts_on(org: &OrgAutomation) -> bool {
    org.matched_alerts
}

pub const MATCHED_ROLE_ALERTS: &str = "matched_role_alerts";

pub static REGISTRY: &[SystemProcess] = &[
    SystemProcess {
        key: MATCHED_ROLE_ALERTS,
        name: "Matched role alerts",
        what_it_does: "Compares a listed role's skill tags, location, employment type, work arrangement and pay with the preferences of job seekers who asked for alerts, and emails those who meet the organisation's minimum skill-match score.",
        personal_information: &[
            "Skills and interests a job seeker chose",
            "Preferred locations, employment types and work arrangements",
            "Minimum salary or rate",
            "Email address",
        ],
        decision_type: DecisionType::SolelyAutomated,
        decision_reason: "The program alone decides which subscribed job seekers hear about a role, which could affect their access to a job opportunity. It does not shortlist, rank or reject applicants.",
        human_oversight: "Recruiters choose the minimum match score and can switch alerts off. An alert only invites the job seeker to apply; a person reviews every application.",
        opt_out: "Job seekers can change or switch off alerts at any time under Applications in their Recruvault account. The organisation can switch matched alerts off under Matched alerts.",
        sources: &[
            "fn:matching::evaluate",
            "job:job-alerts.role-listed",
            "job:job-alerts.subscription-updated",
        ],
        enabled: matched_alerts_on,
    },
    SystemProcess {
        key: "candidate_match_search",
        name: "Candidate match search",
        what_it_does: "When a recruiter searches for opted-in candidates, scores each discoverable profile by whether it meets the clearance level asked for and how many of the requested skills it lists, and returns opaque handles in score order.",
        personal_information: &["Self-declared security clearance level", "Skills", "Location"],
        decision_type: DecisionType::SubstantiallyAssists,
        decision_reason: "The scores and order could influence which candidates a recruiter approaches, so the program is treated as substantially assisting that decision.",
        human_oversight: "A recruiter reviews the results and decides whether to approach anyone. Nothing is sent, shortlisted or rejected automatically.",
        opt_out: "Job seekers appear only if they turn on Discoverable by recruiters under Profile & credentials, and can turn it off at any time.",
        sources: &["fn:matching::rank_profiles"],
        enabled: always,
    },
    SystemProcess {
        key: "retention_purge",
        name: "Scheduled retention deletion",
        what_it_does: "Each night, permanently deletes application answers and documents once they pass the organisation's retention period, and clears abandoned drafts.",
        personal_information: &["Application answers", "Uploaded documents"],
        decision_type: DecisionType::NotSignificant,
        decision_reason: "It deletes data on a fixed schedule the organisation sets. It makes no judgement about the applicant or the outcome of an application.",
        human_oversight: "Owners and Admins set the retention period. Compliance staff can delete an application earlier.",
        opt_out: "Applicants can ask the organisation to delete their information sooner at any time.",
        sources: &["schedule:retention-purge", "job:retention.purge-submission"],
        enabled: always,
    },
    SystemProcess {
        key: "link_expiry_reminders",
        name: "Secure link expiry reminders",
        what_it_does: "Emails a fresh secure link to a recipient whose link expires within 48 hours and who has not yet responded.",
        personal_information: &["Email address", "Role title"],
        decision_type: DecisionType::NotSignificant,
        decision_reason: "A reminder about a request the recipient already received. It does not affect whether or how their application is considered.",
        human_oversight: "A recruiter chose to send the original link and can revoke it at any time.",
        opt_out: "Recipients can ignore the reminder or ask the organisation to revoke the link.",
        sources: &["schedule:expiry-reminders", "job:links.expiry-reminder"],
        enabled: always,
    },
    SystemProcess {
        key: "document_malware_scan",
        name: "Malware scanning of uploads",
        what_it_does: "Scans every uploaded file for malware and checks its real file type before anyone can open it.",
        personal_information: &["Uploaded documents"],
        decision_type: DecisionType::NotSignificant,
        decision_reason: "A security check on the file, not the person. A blocked file can be replaced and the result is never used to assess the applicant.",
        human_oversight: "Staff see each file's scan status and can ask for a replacement.",
        opt_out: "Applicants can upload a different file or contact the organisation.",
        sources: &["fn:scan::scan"],
        enabled: always,
    },
    SystemProcess {
        key: "talent_pool_suggestions",
        name: "Talent pool suggestions",
        what_it_does: "When a role opens or changes, compares the preferences past applicants chose to share with the organisation (skills, locations, clearance level, availability) with the role's skills, location and clearance requirement, and lists people who may fit, with the reason for each.",
        personal_information: &[
            "Skills, locations and availability a past applicant chose to share",
            "Self-declared security clearance level",
            "Date of their last application to the organisation",
        ],
        decision_type: DecisionType::SubstantiallyAssists,
        decision_reason: "The ordered list could influence which past applicants a recruiter invites to a new role, so the program is treated as substantially assisting that decision.",
        human_oversight: "A recruiter reviews each suggestion and chooses to invite or dismiss it. Nobody is contacted, shortlisted or rejected automatically.",
        opt_out: "Only people who asked to be kept in mind for future roles are included. They can withdraw or let the permission lapse at any time under Applications in their Recruvault account.",
        sources: &["job:talent-pool.refresh-suggestions", "fn:matching::clearance_rank"],
        enabled: always,
    },
    SystemProcess {
        key: "application_triage_signals",
        name: "Application must-have filter and integrity signals",
        what_it_does: "Compares an applicant's self-declared clearance level with the minimum a recruiter set for the role, and flags things worth checking: the same resume file, phone or email used by different applicants, a sign-in email that differs from the verified link email, or several applicants from one network address in a short time. Each flag explains itself.",
        personal_information: &[
            "Self-declared security clearance level",
            "Keyed one-way fingerprints of email, phone and resume file",
            "Network address recorded with consent",
        ],
        decision_type: DecisionType::SubstantiallyAssists,
        decision_reason: "The meets/missing view and flags could influence which applications a recruiter looks at first, so the program is treated as substantially assisting that decision.",
        human_oversight: "Nothing is rejected, ranked or hidden. The full list is always one click away, and a recruiter reviews or dismisses every flag with an audited note.",
        opt_out: "Applicants can ask the organisation to review any flag or filter result; a recruiter can dismiss it.",
        sources: &["job:submission.signals"],
        enabled: always,
    },
];

/// Automation that touches personal information but makes no decision about a person.
pub static NOT_DECISIONS: &[(&str, &str)] = &[
    (
        "job:timesheet.approval-request",
        "Emails the client approver the link for a timesheet the contractor submitted. The approver decides.",
    ),
    (
        "job:timesheet.queried",
        "Tells the contractor the approver queried their timesheet, with the approver's comment.",
    ),
    (
        "job:timesheet.contractor-reminder",
        "Reminds a contractor to enter or submit their own timesheet.",
    ),
    (
        "job:timesheet.approver-reminder",
        "Reminds the client approver that a timesheet is waiting for them.",
    ),
    (
        "schedule:timesheet-contractor-reminders",
        "Finds timesheet periods due a contractor reminder for the job above.",
    ),
    (
        "schedule:timesheet-approver-reminders",
        "Finds approvals due a reminder for the job above.",
    ),
    (
        "job:references.deliver-link",
        "Emails a referee the secure link for a reference the candidate nominated them for.",
    ),
    (
        "job:references.reminder",
        "Reminds a referee who has not yet responded. The recruiter reads and weighs every reference themselves.",
    ),
    (
        "schedule:referee-reminders",
        "Finds referees due a reminder for the job above.",
    ),
    (
        "job:courtesy.send-message",
        "Sends a courtesy update (still in progress, or not progressing after a recruiter declined) and reminds reviewers to respond. It reports a decision a person already made, or prompts a person to make one; it decides nothing itself.",
    ),
    (
        "schedule:courtesy-updates",
        "Finds stalled applications, held decline messages and overdue reviewers for the courtesy messages above.",
    ),
    (
        "job:placements.margin-step-reminder",
        "Reminds the recruiter that a margin change they scheduled is due. It decides nothing about the contractor.",
    ),
    (
        "job:placements.licence-expiry-reminder",
        "Reminds the organisation that its own labour hire licence is nearing expiry. It concerns the organisation, not a person.",
    ),
    (
        "job:placements.notify-contractor",
        "Tells a contractor their rate summary was shared or changed after a recruiter did so.",
    ),
    (
        "schedule:placement-margin-steps",
        "Finds scheduled margin changes that are due so the recruiter is reminded.",
    ),
    (
        "schedule:labour-hire-licence-reminders",
        "Finds organisation licences nearing expiry so the organisation is reminded.",
    ),
    (
        "job:clearance.revalidation-reminder",
        "Reminds a job seeker that their own inactive clearance is nearing its revalidation date. It informs them; it decides nothing about them.",
    ),
    (
        "schedule:clearance-reminders",
        "Finds inactive clearances nearing revalidation for the reminder above, using only dates the job seeker recorded.",
    ),
    (
        "job:representation.duplicate",
        "Tells an organisation that another representation exists for an opportunity, without naming the other organisation. It informs; it does not decide anything about the candidate.",
    ),
    (
        "job:talent-pool.renewal-reminder",
        "Reminds a person that their talent pool permission is about to lapse. Renewing is their choice.",
    ),
    (
        "schedule:talent-pool-expiry",
        "Ends talent pool permissions on the expiry date the person agreed to.",
    ),
    (
        "job:request.deliver",
        "Delivers a secure link a recruiter chose to send.",
    ),
    ("job:invitation.deliver", "Delivers a teammate invitation."),
    (
        "job:submission.notify",
        "Tells the role's owner an application arrived.",
    ),
    (
        "schedule:retry-deletions",
        "Retries deletions that were already decided.",
    ),
    (
        "schedule:resume-erasures",
        "Finishes account erasures a job seeker asked for.",
    ),
    ("schedule:reconcile-storage", "Removes orphaned stored objects."),
    ("schedule:prune-ledger", "Removes old delivery bookkeeping."),
    ("schedule:nightly-backup", "Backs up the database."),
    (
        "schedule:migrate-legacy-documents",
        "Re-encrypts documents in the current format.",
    ),
];

pub fn find(key: &str) -> Option<&'static SystemProcess> {
    REGISTRY.iter().find(|p| p.key == key)
}

/// One row of an organisation's register, from either the system registry or its own entries.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterItem {
    pub id: Option<Uuid>,
    pub key: String,
    pub source: &'static str,
    pub name: String,
    pub what_it_does: String,
    pub personal_information: Vec<String>,
    pub decision_type: DecisionType,
    pub decision_label: &'static str,
    pub decision_reason: Option<String>,
    pub human_oversight: String,
    pub opt_out: String,
    pub enabled: bool,
}

pub fn system_items(org: &OrgAutomation) -> Vec<RegisterItem> {
    REGISTRY
        .iter()
        .map(|p| RegisterItem {
            id: None,
            key: p.key.to_owned(),
            source: "recruvault",
            name: p.name.to_owned(),
            what_it_does: p.what_it_does.to_owned(),
            personal_information: p.personal_information.iter().map(|s| s.to_string()).collect(),
            decision_type: p.decision_type,
            decision_label: p.decision_type.label(),
            decision_reason: Some(p.decision_reason.to_owned()),
            human_oversight: p.human_oversight.to_owned(),
            opt_out: p.opt_out.to_owned(),
            enabled: (p.enabled)(org),
        })
        .collect()
}

/// Registered automation that contributed to the application being decided on. Today only a
/// matched-role alert that reached this applicant for this role can.
pub async fn contributors_to_submission(
    request_id: Uuid,
    candidate_account_id: Option<Uuid>,
) -> laravel::Result<Vec<&'static str>> {
    let Some(candidate) = candidate_account_id else {
        return Ok(Vec::new());
    };
    let alerted = db::query!(
        "SELECT 1 FROM job_match_notifications
         WHERE request_id = {request_id} AND candidate_account_id = {candidate} AND status = 'sent' LIMIT 1"
    )
    .select_one()
    .await?
    .is_some();
    Ok(if alerted { vec![MATCHED_ROLE_ALERTS] } else { Vec::new() })
}

/// Audit metadata recording that a person made a pipeline decision, and which registered
/// automation (if any) contributed. Holds IDs and registry keys only.
pub fn human_decision(actor_id: &str, status: &str, contributors: &[&str]) -> serde_json::Value {
    serde_json::json!({
        "decision": {
            "kind": "stage_change",
            "status": status,
            "decidedBy": "human",
            "actorId": actor_id,
            "automationContributed": !contributors.is_empty(),
            "automation": contributors,
            "registryVersion": REGISTRY_VERSION,
        }
    })
}
