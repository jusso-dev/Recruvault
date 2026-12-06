use laravel::db::Json;
use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct DiscoveryProfile {
    #[key]
    pub candidate_account_id: Uuid,
    pub handle: String,
    #[default]
    pub discoverable: bool,
    pub clearance_level: Option<String>,
    pub citizenship: Option<String>,
    pub right_to_work: Option<String>,
    #[default]
    pub skills: Json<Vec<String>>,
    pub location: Option<String>,
    #[default]
    pub updated_at: Timestamp,
}
