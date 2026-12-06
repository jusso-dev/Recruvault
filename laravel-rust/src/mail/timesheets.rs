//! Timesheet emails. The approver's email carries only what they need to decide: the contractor's
//! first name, the role, the period and the total. Never rates or anyone else's hours.

use laravel::time::Timestamp;

use crate::mail::{Email, OrgSender, date_string, escape, from_address};

pub struct ApprovalSummary<'a> {
    pub contractor_first_name: &'a str,
    pub role_title: &'a str,
    pub period: &'a str,
    pub total: &'a str,
}

pub fn approval_request(
    to: &str,
    org: &OrgSender,
    s: &ApprovalSummary<'_>,
    link: &str,
    expires_at: Timestamp,
) -> Email {
    Email {
        to: to.to_owned(),
        from: Some(from_address(Some(org))),
        subject: format!("Timesheet to approve: {} ({})", s.contractor_first_name, s.period),
        heading: "A timesheet is ready for your approval".into(),
        body: format!(
            "{} submitted a timesheet for <strong>{}</strong> through {}: {} for {}. Open the link to see the daily breakdown, then approve it or send a query back. You don't need an account. The link works for one decision and expires on {}.",
            escape(s.contractor_first_name),
            escape(s.role_title),
            escape(&org.org_name),
            escape(s.total),
            escape(s.period),
            date_string(expires_at)
        ),
        cta_label: Some("Review timesheet".into()),
        cta_url: Some(link.to_owned()),
        footer_note: Some("If you are not the right person to approve this timesheet, don't forward this email. Reply to the agency so they can update the approver. Links in Recruvault emails only ever point to your Recruvault domain.".into()),
        ..Email::default()
    }
}

pub fn approval_reminder(
    to: &str,
    org: &OrgSender,
    s: &ApprovalSummary<'_>,
    link: &str,
    expires_at: Timestamp,
) -> Email {
    Email {
        subject: format!(
            "Reminder: timesheet to approve: {} ({})",
            s.contractor_first_name, s.period
        ),
        heading: "A timesheet is still waiting for you".into(),
        ..approval_request(to, org, s, link, expires_at)
    }
}

pub fn contractor_reminder(
    to: &str,
    org: &OrgSender,
    role_title: &str,
    period: &str,
    overdue: bool,
    url: &str,
) -> Email {
    let (subject, heading, lead) = if overdue {
        (
            format!("Your timesheet is overdue: {period}"),
            "Your timesheet hasn't been submitted",
            "The period has ended and no timesheet has been submitted yet.",
        )
    } else {
        (
            format!("Timesheet due today: {period}"),
            "Your timesheet is due",
            "Today is the last day of this timesheet period.",
        )
    };
    Email {
        to: to.to_owned(),
        from: Some(from_address(Some(org))),
        subject,
        heading: heading.into(),
        body: format!(
            "{lead} Enter your time for <strong>{}</strong> ({}) and submit it for approval so {} can process it.",
            escape(role_title),
            escape(period),
            escape(&org.org_name)
        ),
        cta_label: Some("Enter timesheet".into()),
        cta_url: Some(url.to_owned()),
        ..Email::default()
    }
}

pub fn contractor_queried(to: &str, org: &OrgSender, role_title: &str, period: &str, url: &str) -> Email {
    Email {
        to: to.to_owned(),
        from: Some(from_address(Some(org))),
        subject: format!("Your timesheet was queried: {period}"),
        heading: "Your timesheet needs a change".into(),
        body: format!(
            "The approver queried your timesheet for <strong>{}</strong> ({}). Sign in to read their comment, correct the timesheet and submit it again.",
            escape(role_title),
            escape(period)
        ),
        cta_label: Some("Open timesheet".into()),
        cta_url: Some(url.to_owned()),
        ..Email::default()
    }
}
