//! Reference-check emails: the candidate's prompt to nominate, and the referee's request and
//! reminders. Referee emails say who is asking and why, and that the address isn't shared.

use laravel::time::Timestamp;

use super::{Email, OrgSender, date_string, escape, from_address};

const REFEREE_FOOTER: &str = "The candidate nominated you and agreed to this contact. Recruvault uses your email only to send this reference request; the recruiter never sees it. Links in Recruvault emails only ever point to your Recruvault domain.";

pub fn requested(to: &str, org: &OrgSender, role_title: &str, link: &str) -> Email {
    Email {
        to: to.to_owned(),
        from: Some(from_address(Some(org))),
        subject: format!("{} has asked for your referees — {role_title}", org.org_name),
        heading: "Your referees, on your terms".into(),
        body: format!(
            "{} has asked for referees for your application for <strong>{}</strong>. You choose who to nominate, and each referee is contacted only about this application. The recruiter sees their name, relationship and organisation, never their contact details.",
            escape(&org.org_name),
            escape(role_title)
        ),
        cta_label: Some("Nominate referees".into()),
        cta_url: Some(link.to_owned()),
        ..Email::default()
    }
}

pub fn referee_request(
    to: &str,
    org: &OrgSender,
    candidate: &str,
    role_title: &str,
    link: &str,
    expires_at: Timestamp,
) -> Email {
    Email {
        to: to.to_owned(),
        from: Some(from_address(Some(org))),
        subject: format!("Reference request for {candidate} — {role_title}"),
        heading: format!("{} asked you to be a referee", escape(candidate)),
        body: format!(
            "{} is considering <strong>{}</strong> for <strong>{}</strong> and has asked for a short reference. A few structured questions take about five minutes, or you can decline. This link expires on {}.",
            escape(&org.org_name),
            escape(candidate),
            escape(role_title),
            date_string(expires_at)
        ),
        cta_label: Some("Open reference request".into()),
        cta_url: Some(link.to_owned()),
        footer_note: Some(REFEREE_FOOTER.into()),
        ..Email::default()
    }
}

pub fn referee_reminder(
    to: &str,
    org: &OrgSender,
    candidate: &str,
    role_title: &str,
    link: &str,
    expires_at: Timestamp,
) -> Email {
    Email {
        subject: format!("Reminder: reference request for {candidate} — {role_title}"),
        heading: "A reminder about your reference request".into(),
        body: format!(
            "{} is still waiting on your reference for <strong>{}</strong> ({}). It takes about five minutes, or you can decline from the same link. It expires on {}.",
            escape(&org.org_name),
            escape(candidate),
            escape(role_title),
            date_string(expires_at)
        ),
        ..referee_request(to, org, candidate, role_title, link, expires_at)
    }
}
