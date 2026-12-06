use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum CourtesyKind {
    InProgress,
    NotProgressing,
    ReviewerNudge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum CourtesyStatus {
    Scheduled,
    Sent,
    Suppressed,
    Cancelled,
}

/// One courtesy email or reviewer nudge for a submission. Holds no address or message text, only
/// what was sent, to whom by account, and when.
#[model]
pub struct CourtesyMessage {
    pub id: Uuid,
    pub org_id: Uuid,
    pub submission_id: Uuid,
    pub kind: CourtesyKind,
    #[default]
    pub status: CourtesyStatus,
    pub reviewer_user_id: Option<String>,
    pub send_after: Timestamp,
    pub sent_at: Option<Timestamp>,
    pub created_by: Option<String>,
    #[default]
    pub created_at: Timestamp,
}
