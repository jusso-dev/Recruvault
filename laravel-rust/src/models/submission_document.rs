use laravel::model::model;
use laravel::str::Uuid;

#[model]
pub struct SubmissionDocument {
    pub id: Uuid,
    pub submission_id: Uuid,
    pub field_id: Uuid,
    pub document_id: Uuid,
}
