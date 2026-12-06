use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct ErasureRecord {
    pub id: Uuid,
    pub subject_type: String,
    pub subject_id: String,
    pub access_revoked_at: Option<Timestamp>,
    pub keys_shredded_at: Option<Timestamp>,
    pub cleanup_pending_at: Option<Timestamp>,
    pub cleanup_finished_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub objects_queued: i32,
}
