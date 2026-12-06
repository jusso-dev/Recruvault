use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct SavedRole {
    pub id: Uuid,
    pub candidate_account_id: Uuid,
    pub request_id: Uuid,
    #[default]
    pub created_at: Timestamp,
}
