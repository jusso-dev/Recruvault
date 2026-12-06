use laravel::db::Json;
use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct TalentPoolSuggestion {
    pub id: Uuid,
    pub org_id: Uuid,
    pub request_id: Uuid,
    pub opt_in_id: Uuid,
    #[default]
    pub score: i32,
    #[default]
    pub matched_skills: Json<Vec<String>>,
    pub clearance_met: Option<bool>,
    #[default]
    pub status: String,
    pub shown_at: Option<Timestamp>,
    pub access_token_id: Option<Uuid>,
    pub decided_by: Option<String>,
    pub decided_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
