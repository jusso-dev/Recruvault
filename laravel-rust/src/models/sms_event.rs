use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct SmsEvent {
    pub id: Uuid,
    pub org_id: Uuid,
    pub recipient_suffix: String,
    pub status: String,
    #[default]
    pub created_at: Timestamp,
}
