use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::ScanStatus;

#[model]
pub struct WalletDocument {
    pub id: Uuid,
    pub candidate_account_id: Uuid,
    pub kind: String,
    pub file_name: String,
    pub content_type: String,
    pub storage_key: String,
    pub checksum: Option<String>,
    #[default]
    pub scan_status: ScanStatus,
    #[default]
    pub created_at: Timestamp,
    pub original_content_type: Option<String>,
    pub dek_id: Option<Uuid>,
    #[default]
    pub envelope_version: i32,
}
