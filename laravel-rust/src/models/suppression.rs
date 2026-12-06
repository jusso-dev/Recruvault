use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct Suppression {
    pub id: Uuid,
    pub email: String,
    pub reason: String,
    #[default]
    pub created_at: Timestamp,
}
