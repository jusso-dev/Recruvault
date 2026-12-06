use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct OutboxEvent {
    pub id: Uuid,
    pub event_name: String,
    #[default]
    pub event_version: i32,
    pub owner_scope: Option<String>,
    pub payload: serde_json::Value,
    pub dedupe_key: String,
    #[default]
    pub state: String,
    #[default]
    pub attempts: i32,
    #[default]
    pub available_at: Timestamp,
    pub published_at: Option<Timestamp>,
    pub last_error: Option<String>,
    #[default]
    pub created_at: Timestamp,
}
