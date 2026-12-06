use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

/// An organisation's candidate courtesy guarantee. Organisations without a row use the defaults.
#[model(table = "courtesy_settings")]
pub struct CourtesySettings {
    #[key]
    pub org_id: Uuid,
    #[default]
    pub enabled: bool,
    #[default]
    pub candidate_deadline_days: i32,
    #[default]
    pub reviewer_deadline_days: i32,
    pub in_progress_template: Option<String>,
    pub not_progressing_template: Option<String>,
    pub updated_by: Option<String>,
    #[default]
    pub updated_at: Timestamp,
}
