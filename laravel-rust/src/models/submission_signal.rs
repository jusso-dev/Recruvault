use laravel::db::Json;
use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    DuplicateResume,
    SharedPhone,
    SharedEmail,
    AccountEmailMismatch,
    SameNetworkBurst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SignalSeverity {
    Info,
    Warn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SignalStatus {
    Open,
    Reviewed,
    Dismissed,
}

#[model(table = "submission_signals")]
pub struct SubmissionSignal {
    pub id: Uuid,
    pub org_id: Uuid,
    pub submission_id: Uuid,
    pub kind: SignalKind,
    pub severity: SignalSeverity,
    pub explanation: String,
    #[default]
    pub related_submission_ids: Json<Vec<Uuid>>,
    #[default]
    pub status: SignalStatus,
    pub review_note: Option<String>,
    pub reviewed_by: Option<String>,
    pub reviewed_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
