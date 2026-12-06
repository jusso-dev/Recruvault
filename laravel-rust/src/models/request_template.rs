use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct RequestTemplate {
    pub id: Uuid,
    pub org_id: Uuid,
    pub name: String,
    pub definition: serde_json::Value,
    pub created_by: String,
    #[default]
    pub created_at: Timestamp,
}
