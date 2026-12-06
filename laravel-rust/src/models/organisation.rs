use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::SendingMode;

#[model]
pub struct Organisation {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    #[default]
    pub branding: serde_json::Value,
    #[default]
    pub sending_mode: SendingMode,
    pub sending_domain: Option<String>,
    pub sending_domain_verified_at: Option<Timestamp>,
    #[default]
    pub retention_days: i32,
    #[default]
    pub purge_on_close: bool,
    #[default]
    pub created_at: Timestamp,
    pub resend_domain_id: Option<String>,
}
