//! SMS through AWS SNS with per-tenant usage tracking. Only the recipient's last three digits are
//! recorded, and the body carries a secure link, so it's never logged.

use laravel::db;
use laravel::str::Uuid;

use crate::config::recruvault::Recruvault;

async fn record(org_id: Uuid, to: &str, status: &str) -> laravel::Result<()> {
    let suffix: String = to.chars().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect();
    db::query!("INSERT INTO sms_events (org_id, recipient_suffix, status) VALUES ({org_id}, {suffix}, {status})")
        .insert()
        .await?;
    Ok(())
}

/// Returns `true` when SNS accepted the message and `false` when SMS is disabled.
pub async fn send(org_id: Uuid, to: &str, message: &str) -> laravel::Result<bool> {
    if !Recruvault::current().sms_enabled {
        let status = if laravel::config().app.env.is_production() {
            "skipped_disabled"
        } else {
            "skipped_dev"
        };
        tracing::info!(%org_id, status, "sms not sent (SMS_ENABLED is not true)");
        record(org_id, to, status).await?;
        return Ok(false);
    }

    let region = laravel::config()
        .section::<crate::documents::storage::StorageConfig>()
        .region
        .clone();
    let shared = aws_config::from_env()
        .region(aws_config::Region::new(region))
        .load()
        .await;
    let client = aws_sdk_sns::Client::new(&shared);
    let attribute = aws_sdk_sns::types::MessageAttributeValue::builder()
        .data_type("String")
        .string_value("Transactional")
        .build()
        .map_err(|error| laravel::Error::msg(error.to_string()))?;

    let published = client
        .publish()
        .phone_number(to)
        .message(message)
        .message_attributes("AWS.SNS.SMS.SMSType", attribute)
        .send()
        .await;

    match published {
        Ok(_) => {
            record(org_id, to, "sent").await?;
            Ok(true)
        }
        Err(error) => {
            record(org_id, to, "failed").await?;
            Err(laravel::Error::msg(format!(
                "SMS delivery failed: {}",
                crate::observability::redact(&error.to_string())
            )))
        }
    }
}
