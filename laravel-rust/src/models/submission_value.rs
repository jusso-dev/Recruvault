use laravel::model::model;
use laravel::str::Uuid;

#[model]
pub struct SubmissionValue {
    pub id: Uuid,
    pub submission_id: Uuid,
    pub field_id: Uuid,
    pub value_encrypted: String,
    pub dek_id: Uuid,
}
