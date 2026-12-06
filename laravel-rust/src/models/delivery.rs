use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::{DeliveryChannel, DeliveryStatus};

#[model]
pub struct Delivery {
    pub id: Uuid,
    pub request_id: Uuid,
    pub access_token_id: Uuid,
    pub channel: DeliveryChannel,
    pub recipient: String,
    #[default]
    pub status: DeliveryStatus,
    pub provider_message_id: Option<String>,
    #[default]
    pub updated_at: Timestamp,
    #[default]
    pub created_at: Timestamp,
}
