use laravel::db::Json;
use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::{RequestStatus, ViewMode};

#[model(table = "requests")]
pub struct JobRequest {
    pub id: Uuid,
    pub org_id: Uuid,
    pub created_by: String,
    pub title: String,
    pub description: Option<String>,
    #[default]
    pub status: RequestStatus,
    #[default]
    pub listed: bool,
    pub expires_at: Option<Timestamp>,
    #[default]
    pub consent_required: bool,
    #[default]
    pub consent_notice_version: String,
    pub consent_purpose: Option<String>,
    pub nda_document_id: Option<Uuid>,
    pub jd_document_id: Option<Uuid>,
    #[default]
    pub jd_view_mode: ViewMode,
    pub closed_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub nda_view_mode: ViewMode,
    pub location: Option<String>,
    pub employment_type: Option<String>,
    pub work_arrangement: Option<String>,
    pub salary_min: Option<i32>,
    pub salary_max: Option<i32>,
    pub salary_period: Option<String>,
    #[default]
    pub skills: Json<Vec<String>>,
    pub opportunity_ref: Option<String>,
    #[default]
    pub representation_required: bool,
    pub clearance_required: Option<String>,
    #[default]
    pub clearance_sponsor: String,
}
