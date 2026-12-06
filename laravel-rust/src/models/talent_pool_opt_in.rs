use laravel::db::Json;
use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct TalentPoolOptIn {
    pub id: Uuid,
    pub candidate_account_id: Uuid,
    pub org_id: Uuid,
    #[default]
    pub skills: Json<Vec<String>>,
    #[default]
    pub locations: Json<Vec<String>>,
    pub clearance_level: Option<String>,
    pub availability: Option<String>,
    #[default]
    pub granted_at: Timestamp,
    pub expires_at: Timestamp,
    pub revoked_at: Option<Timestamp>,
    pub expired_at: Option<Timestamp>,
    pub reminder_sent_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
