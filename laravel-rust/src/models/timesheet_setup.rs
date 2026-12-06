use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum TimesheetUnit {
    Hours,
    Days,
}

impl TimesheetUnit {
    /// The most a contractor can record for one day.
    pub fn daily_max(self) -> f64 {
        match self {
            TimesheetUnit::Hours => 24.0,
            TimesheetUnit::Days => 1.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TimesheetUnit::Hours => "hours",
            TimesheetUnit::Days => "days",
        }
    }
}

/// Timesheet capture for one placed submission. The approver's name and email are sealed under
/// `dek_id`, which also seals the contractor's notes and the approver's comments.
#[model]
pub struct TimesheetSetup {
    pub id: Uuid,
    pub org_id: Uuid,
    pub submission_id: Uuid,
    pub approver_name_encrypted: String,
    pub approver_email_encrypted: String,
    pub dek_id: Uuid,
    /// ISO weekday the period ends on: 1 is Monday, 7 is Sunday.
    #[default]
    pub period_end_weekday: i32,
    #[default]
    pub unit: TimesheetUnit,
    pub expected_quantity: Option<f64>,
    pub starts_on: Date,
    pub enabled_by: String,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
