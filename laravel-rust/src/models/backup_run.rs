use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct BackupRun {
    pub id: Uuid,
    pub trigger: String,
    pub dedupe_key: String,
    #[default]
    pub status: String,
    pub object_key: Option<String>,
    pub size_bytes: Option<i32>,
    pub checksum: Option<String>,
    pub error: Option<String>,
    #[default]
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
}
