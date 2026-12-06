use laravel::db::Json;
use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

/// A referee the candidate nominated for one application. Only name, relationship and
/// organisation are readable by the organisation; contact details are sealed for the system.
#[model]
pub struct Referee {
    pub id: Uuid,
    pub submission_id: Uuid,
    pub org_id: Uuid,
    pub candidate_account_id: Option<Uuid>,
    pub access_token_id: Option<Uuid>,
    pub name: String,
    pub relationship: String,
    pub organisation: String,
    #[serde(skip)]
    pub contact_encrypted: Option<String>,
    #[serde(skip)]
    pub contact_dek_id: Option<Uuid>,
    #[default]
    pub flags: Json<Vec<String>>,
    #[default]
    pub questions: Json<Vec<RefereeQuestion>>,
    #[default]
    pub status: RefereeStatus,
    pub consent_notice_version: String,
    #[default]
    pub consented_at: Timestamp,
    #[default]
    pub reminders_sent: i32,
    pub last_reminded_at: Option<Timestamp>,
    pub opened_at: Option<Timestamp>,
    pub verified_at: Option<Timestamp>,
    pub responded_at: Option<Timestamp>,
    pub declined_at: Option<Timestamp>,
    pub withdrawn_at: Option<Timestamp>,
    #[serde(skip)]
    pub response_encrypted: Option<String>,
    #[serde(skip)]
    pub response_dek_id: Option<Uuid>,
    pub purged_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}

impl Referee {
    /// Still waiting on the referee, so the candidate may withdraw them and reminders apply.
    pub fn is_pending(&self) -> bool {
        matches!(
            self.status,
            RefereeStatus::Requested | RefereeStatus::Opened | RefereeStatus::Verified
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum RefereeStatus {
    #[default]
    Requested,
    Opened,
    Verified,
    Responded,
    Declined,
    Withdrawn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionKind {
    ShortText,
    LongText,
    YesNo,
}

/// One questionnaire item. Each referee keeps a snapshot, so editing the organisation's template
/// never changes a questionnaire already sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefereeQuestion {
    pub key: String,
    pub label: String,
    pub kind: QuestionKind,
    pub required: bool,
}
