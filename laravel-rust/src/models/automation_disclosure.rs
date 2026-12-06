use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

/// One generated privacy-policy disclosure, kept unchanged as evidence of what was published.
#[model]
pub struct AutomationDisclosure {
    pub id: Uuid,
    pub org_id: Uuid,
    pub version: i32,
    pub registry_version: String,
    pub body: String,
    pub sha256: String,
    pub generated_by: String,
    #[default]
    pub created_at: Timestamp,
}
