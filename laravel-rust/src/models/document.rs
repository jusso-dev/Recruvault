use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::{DocumentKind, ScanStatus};

#[model]
pub struct Document {
    pub id: Uuid,
    pub org_id: Option<Uuid>,
    pub kind: DocumentKind,
    pub file_name: String,
    pub content_type: String,
    pub size_bytes: Option<i32>,
    pub storage_key: String,
    pub checksum: Option<String>,
    #[default]
    pub scan_status: ScanStatus,
    #[default]
    pub watermark_required: bool,
    #[default]
    pub created_at: Timestamp,
    pub original_content_type: Option<String>,
    pub dek_id: Option<Uuid>,
    #[default]
    pub envelope_version: i32,
}
