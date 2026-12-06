use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct DocumentMigration {
    pub id: Uuid,
    pub table_name: String,
    pub document_id: Uuid,
    pub old_storage_key: String,
    pub new_storage_key: String,
    pub dek_id: Option<Uuid>,
    #[default]
    pub state: String,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
    #[default]
    pub attempts: i32,
    pub last_error: Option<String>,
}
