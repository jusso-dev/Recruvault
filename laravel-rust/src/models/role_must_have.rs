use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MustHaveKind {
    /// The applicant's self-declared clearance level is at or above `value` (a clearance code).
    MinClearance,
}

#[model(table = "role_must_haves")]
pub struct RoleMustHave {
    pub id: Uuid,
    pub org_id: Uuid,
    pub request_id: Uuid,
    pub kind: MustHaveKind,
    pub value: String,
    pub created_by: String,
    #[default]
    pub created_at: Timestamp,
}
