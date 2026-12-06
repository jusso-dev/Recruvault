//! Tells an organisation that one of its represented candidates now also has a representation
//! with another agency for the same opportunity. It never names the other agency.

use laravel::db;
use laravel::queue::{Queueable, job};
use laravel::str::Uuid;

use crate::domain::representation::DUPLICATE_NOTICE;
use crate::domain::tokens::app_url;
use crate::jobs::ledger::{self, Outcome};
use crate::mail::{self, Email, escape};

#[derive(Queueable)]
pub struct NotifyDuplicateRepresentation {
    pub consent_id: Uuid,
}

#[job(tries = 4, backoff = [30.seconds(), 2.minutes()], name = "representation.duplicate")]
impl NotifyDuplicateRepresentation {
    async fn handle(self) -> laravel::Result<()> {
        let id = self.consent_id;
        let Some(row) = db::query!(
            "SELECT c.request_id, c.submission_id, c.opportunity_ref, r.title, u.email
             FROM representation_consents c JOIN requests r ON r.id = c.request_id
             JOIN \"user\" u ON u.id = r.created_by WHERE c.id = {id}"
        )
        .select_one()
        .await?
        else {
            return Ok(());
        };

        ledger::once(&format!("representation/duplicate:{id}"), || async {
            let request_id: Uuid = row.try_get("request_id")?;
            let path = match row.try_get::<Option<Uuid>>("submission_id")? {
                Some(submission) => format!("/dashboard/requests/{request_id}/submissions/{submission}"),
                None => format!("/dashboard/requests/{request_id}"),
            };
            mail::send(duplicate_alert(
                &row.try_get::<String>("email")?,
                &row.try_get::<String>("title")?,
                row.try_get::<Option<String>>("opportunity_ref")?
                    .as_deref()
                    .unwrap_or_default(),
                &app_url(&path),
            ))
            .await?;
            Ok(())
        })
        .await
        .map(|_: Outcome| ())
    }
}

pub fn duplicate_alert(to: &str, request_title: &str, opportunity_ref: &str, review_url: &str) -> Email {
    Email {
        to: to.to_owned(),
        subject: format!("Representation warning — {opportunity_ref}"),
        heading: "Another representation exists for this opportunity".into(),
        body: format!(
            "{DUPLICATE_NOTICE} A candidate you represent for <strong>{}</strong> ({}) has also given another agency consent to represent them for the same opportunity. Buyers usually withdraw every submission when two agencies put forward the same candidate. Check with the candidate before you submit.",
            escape(request_title),
            escape(opportunity_ref),
        ),
        cta_label: Some("Open in Recruvault".into()),
        cta_url: Some(review_url.to_owned()),
        ..Email::default()
    }
}
