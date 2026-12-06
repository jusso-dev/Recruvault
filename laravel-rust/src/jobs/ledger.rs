//! The consumer idempotency ledger. A queued job can run more than once (a retry after the side
//! effect succeeded but the job didn't finish), so side effects like sending an invitation run
//! through [`once`], which claims a key and records completion. Keys share the outbox table with
//! the TypeScript app's ledger, so a send recorded there isn't repeated after the switch.

use laravel::db;
use laravel::time::{SignedDuration, Timestamp};

const LEASE: SignedDuration = SignedDuration::from_mins(10);

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Ran,
    Duplicate,
}

/// Another worker is mid-way through this key. Retryable.
#[derive(Debug, thiserror::Error)]
#[error("Another worker is handling this event.")]
pub struct ConsumerBusy;

pub async fn once<F, Fut>(key: &str, side_effect: F) -> laravel::Result<Outcome>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = laravel::Result<()>>,
{
    let dedupe_key = format!("consumed:{key}");
    let now: Timestamp = laravel::now().into();
    let lease = now.checked_add(LEASE).unwrap_or(now);

    // Take over only an abandoned claim...
    let claimed: Option<laravel::str::Uuid> = db::query!(
        "INSERT INTO outbox_events (event_name, payload, dedupe_key, state, available_at)
         VALUES ('consumer/ledger', '{{}}'::jsonb, {dedupe_key}, 'consuming', {lease})
         ON CONFLICT (dedupe_key) DO UPDATE SET available_at = EXCLUDED.available_at, attempts = outbox_events.attempts + 1
           WHERE outbox_events.state = 'consuming' AND outbox_events.available_at <= {now}
         RETURNING id"
    )
    .scalar()
    .await?;

    let Some(id) = claimed else {
        let state: Option<String> = db::query!("SELECT state FROM outbox_events WHERE dedupe_key = {dedupe_key}")
            .scalar()
            .await?;
        if state.as_deref() == Some("consumed") {
            return Ok(Outcome::Duplicate);
        }
        return Err(ConsumerBusy.into());
    };

    if let Err(error) = side_effect().await {
        db::query!("DELETE FROM outbox_events WHERE id = {id} AND state = 'consuming'")
            .delete()
            .await?;
        return Err(error);
    }

    let done: Timestamp = laravel::now().into();
    db::query!("UPDATE outbox_events SET state = 'consumed', published_at = {done} WHERE id = {id}")
        .update()
        .await?;

    Ok(Outcome::Ran)
}
