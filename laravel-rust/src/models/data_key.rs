use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct DataKey {
    pub id: Uuid,
    pub wrapped_key: Option<String>,
    pub key_source: String,
    #[default]
    pub created_at: Timestamp,
    pub shredded_at: Option<Timestamp>,
    #[default]
    pub wrap_mode: String,
    pub owner_type: Option<String>,
    pub owner_id: Option<Uuid>,
    pub purpose: Option<String>,
    #[default]
    pub key_version: i32,
    pub aad: Option<String>,
    pub render_wrapped: Option<String>,
}
