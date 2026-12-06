use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};

/// AGSVA clearance status as the holder declares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ClearanceStatus {
    /// A sponsor holds an interest.
    Active,
    /// No sponsor; a DISP member can reactivate it quickly until the revalidation date.
    Inactive,
    /// Past revalidation without renewal; needs a full new application.
    Expired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ClearanceSponsorType {
    Commonwealth,
    Disp,
    Unknown,
}

/// The lifecycle half of a seeker's clearance. The level and CSID live in the encrypted
/// `clearance_level` and `clearance_id` wallet items.
#[model]
pub struct ClearanceRecord {
    #[key]
    pub candidate_account_id: Uuid,
    pub status: ClearanceStatus,
    #[default]
    pub sponsor_type: ClearanceSponsorType,
    pub details_encrypted: Option<String>,
    pub dek_id: Option<Uuid>,
    pub next_revalidation_on: Option<Date>,
    #[default]
    pub changing_employer: bool,
    #[default]
    pub reminders_enabled: bool,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}

/// A recruiter's record that they confirmed a submitted clearance with the sponsor's Security
/// Officer. Never an AGSVA verification.
#[model]
pub struct ClearanceAttestation {
    pub id: Uuid,
    pub submission_id: Uuid,
    pub org_id: Uuid,
    pub attested_by: String,
    pub confirmed_on: Date,
    pub details_encrypted: String,
    pub dek_id: Uuid,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
