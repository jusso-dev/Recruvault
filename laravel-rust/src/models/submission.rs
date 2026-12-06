use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::SubmissionStatus;

#[model]
pub struct Submission {
    pub id: Uuid,
    pub request_id: Uuid,
    pub candidate_account_id: Option<Uuid>,
    pub access_token_id: Option<Uuid>,
    pub responder_email: Option<String>,
    #[default]
    pub status: SubmissionStatus,
    pub submitted_at: Option<Timestamp>,
    pub purged_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
