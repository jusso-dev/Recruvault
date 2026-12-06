use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Recommendation {
    Recommend,
    DoNotRecommend,
}

/// A reviewer's response to a shared submission. The note is encrypted under the organisation's
/// key like the application's own answers.
#[model(table = "reviewer_feedback")]
pub struct ReviewerFeedback {
    pub id: Uuid,
    pub org_id: Uuid,
    pub submission_id: Uuid,
    pub user_id: String,
    pub recommendation: Recommendation,
    pub note_encrypted: Option<String>,
    pub dek_id: Option<Uuid>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
