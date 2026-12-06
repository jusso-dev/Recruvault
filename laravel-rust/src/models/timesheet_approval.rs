use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::TokenPurpose;

/// An emailed approval link for one submitted timesheet. Only the token's hash is stored; the
/// decision closes it, and a resubmission revokes it.
#[model]
pub struct TimesheetApproval {
    pub id: Uuid,
    pub timesheet_id: Uuid,
    pub token_hash: String,
    #[default]
    pub purpose: TokenPurpose,
    pub expires_at: Timestamp,
    pub revoked_at: Option<Timestamp>,
    pub decided_at: Option<Timestamp>,
    pub decision: Option<String>,
    pub comment_encrypted: Option<String>,
    #[default]
    pub reminders_sent: i32,
    pub last_reminded_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
}
