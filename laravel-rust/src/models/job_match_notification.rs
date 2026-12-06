use laravel::db::Json;
use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct JobMatchNotification {
    pub id: Uuid,
    pub org_id: Uuid,
    pub request_id: Uuid,
    pub candidate_account_id: Uuid,
    pub match_score: i32,
    #[default]
    pub matched_skills: Json<Vec<String>>,
    #[default]
    pub status: String,
    pub provider_message_id: Option<String>,
    pub sent_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
