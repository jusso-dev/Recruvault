//! Referee emails. The first link goes once through the ledger; reminders claim their slot on the
//! referee row, so a retried job never emails a referee twice.

use laravel::queue::{Queueable, job};
use laravel::str::Uuid;

use crate::domain::references;
use crate::jobs::ledger;

#[derive(Queueable)]
pub struct DeliverRefereeLink {
    pub referee_id: Uuid,
}

#[job(tries = 4, backoff = [30.seconds(), 2.minutes(), 10.minutes()], name = "references.deliver-link")]
impl DeliverRefereeLink {
    async fn handle(self) -> laravel::Result<()> {
        let referee_id = self.referee_id;
        ledger::once(&format!("referee/link:{referee_id}"), || {
            references::deliver_link(referee_id)
        })
        .await?;
        Ok(())
    }
}

/// Sends reminder `sent + 1` to a referee who hasn't responded.
#[derive(Queueable)]
pub struct SendRefereeReminder {
    pub referee_id: Uuid,
    pub sent: i32,
}

#[job(tries = 3, backoff = [5.minutes()], name = "references.reminder")]
impl SendRefereeReminder {
    async fn handle(self) -> laravel::Result<()> {
        references::send_reminder(self.referee_id, self.sent).await
    }
}

/// Day 2 and day 5 reminders, then nothing more.
pub async fn queue_referee_reminders() -> laravel::Result<usize> {
    let due = references::due_reminders().await?;
    for (referee_id, sent) in &due {
        SendRefereeReminder {
            referee_id: *referee_id,
            sent: *sent,
        }
        .dispatch()
        .await?;
    }
    Ok(due.len())
}
