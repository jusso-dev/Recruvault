//! Integrity signals for a newly submitted application, off the request thread. The job reads
//! only keyed fingerprints written with the submission, so it never needs the organisation's key.

use laravel::queue::{Queueable, job};
use laravel::str::Uuid;

use crate::domain::signals;

#[derive(Queueable)]
pub struct ComputeSubmissionSignals {
    pub submission_id: Uuid,
}

#[job(tries = 3, backoff = [30.seconds(), 2.minutes()], name = "submission.signals")]
impl ComputeSubmissionSignals {
    async fn handle(self) -> laravel::Result<()> {
        signals::compute(self.submission_id).await
    }
}
