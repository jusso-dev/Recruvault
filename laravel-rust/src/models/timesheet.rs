use laravel::db::Json;
use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum TimesheetStatus {
    Draft,
    Submitted,
    Queried,
    Approved,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimesheetEntry {
    pub date: Date,
    pub quantity: f64,
}

/// One revision of one period. An approved revision is locked; a correction is the next
/// revision, so the history stays.
#[model]
pub struct Timesheet {
    pub id: Uuid,
    pub setup_id: Uuid,
    pub org_id: Uuid,
    pub period_start: Date,
    pub period_end: Date,
    #[default]
    pub revision: i32,
    #[default]
    pub status: TimesheetStatus,
    #[default]
    pub entries: Json<Vec<TimesheetEntry>>,
    pub notes_encrypted: Option<String>,
    #[default]
    pub total: f64,
    pub submitted_at: Option<Timestamp>,
    pub approved_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
