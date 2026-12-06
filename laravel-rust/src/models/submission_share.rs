use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct SubmissionShare {
    pub id: Uuid,
    pub submission_id: Uuid,
    pub user_id: String,
    #[default]
    pub created_at: Timestamp,
}
