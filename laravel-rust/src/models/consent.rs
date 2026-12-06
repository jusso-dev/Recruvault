use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::ConsentType;

#[model]
pub struct Consent {
    pub id: Uuid,
    pub submission_id: Uuid,
    #[column("type")]
    pub kind: ConsentType,
    pub notice_version: String,
    #[default]
    pub accepted_at: Timestamp,
    pub ip: Option<String>,
}
