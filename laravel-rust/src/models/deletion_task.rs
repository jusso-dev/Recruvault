use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct DeletionTask {
    pub id: Uuid,
    pub storage_key: String,
    pub owner_scope: Option<String>,
    #[default]
    pub state: String,
    #[default]
    pub attempts: i32,
    #[default]
    pub available_at: Timestamp,
    pub last_error: Option<String>,
    #[default]
    pub created_at: Timestamp,
    pub completed_at: Option<Timestamp>,
    pub erasure_id: Option<Uuid>,
}
