use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct CandidateAccount {
    pub id: Uuid,
    pub user_id: String,
    pub phone: Option<String>,
    #[default]
    pub created_at: Timestamp,
}
