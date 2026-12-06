use laravel::db::Json;
use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct JobAlertSubscription {
    #[key]
    pub candidate_account_id: Uuid,
    #[default]
    pub enabled: bool,
    #[default]
    pub skills: Json<Vec<String>>,
    #[default]
    pub locations: Json<Vec<String>>,
    #[default]
    pub employment_types: Json<Vec<String>>,
    #[default]
    pub work_arrangements: Json<Vec<String>>,
    pub minimum_salary: Option<i32>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
