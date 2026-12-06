//! Courtesy updates and reviewer nudges, one job per message so a failed send is retried alone.

use laravel::queue::{Queueable, job};
use laravel::str::Uuid;

use crate::domain::courtesy;

#[derive(Queueable)]
pub struct SendCourtesyMessage {
    pub message_id: Uuid,
}

#[job(tries = 3, backoff = [5.minutes(), 30.minutes()], name = "courtesy.send-message")]
impl SendCourtesyMessage {
    async fn handle(self) -> laravel::Result<()> {
        courtesy::deliver(self.message_id).await
    }
}

/// Schedules newly due updates and nudges, then queues every message whose time has come.
pub async fn queue_courtesy_messages() -> laravel::Result<usize> {
    courtesy::schedule_due_updates().await?;
    let due = courtesy::due_message_ids().await?;
    for message_id in &due {
        SendCourtesyMessage {
            message_id: *message_id,
        }
        .dispatch()
        .await?;
    }
    Ok(due.len())
}
