use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model(table = "recruiter_match_settings")]
pub struct RecruiterMatchSettings {
    #[key]
    pub org_id: Uuid,
    #[default]
    pub enabled: bool,
    #[default]
    pub minimum_match_score: i32,
    pub updated_by: String,
    #[default]
    pub updated_at: Timestamp,
}
