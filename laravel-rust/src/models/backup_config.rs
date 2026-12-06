use laravel::model::model;
use laravel::time::Timestamp;

#[model(table = "backup_config")]
pub struct BackupConfig {
    #[default]
    pub id: String,
    #[default]
    pub enabled: bool,
    #[default]
    pub hour_utc: i32,
    #[default]
    pub retain_count: i32,
    pub r2_account_id: String,
    pub r2_bucket: String,
    pub r2_access_key_id: String,
    pub r2_secret_wrapped: String,
    pub backup_key_wrapped: String,
    pub updated_by: Option<String>,
    #[default]
    pub updated_at: Timestamp,
}
