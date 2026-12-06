use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

/// A candidate's grant letting one organisation represent them for one role, or for one buyer
/// opportunity reference. Never holds the candidate's email, only a keyed hash for matching.
#[model]
pub struct RepresentationConsent {
    pub id: Uuid,
    pub org_id: Uuid,
    pub request_id: Uuid,
    pub submission_id: Option<Uuid>,
    pub scope: String,
    pub opportunity_ref: Option<String>,
    pub candidate_account_id: Option<Uuid>,
    #[serde(skip)]
    pub email_hash: String,
    pub notice_version: String,
    pub notice_text: String,
    #[default]
    pub granted_at: Timestamp,
    pub expires_at: Option<Timestamp>,
    pub revoked_at: Option<Timestamp>,
    pub duplicate_detected_at: Option<Timestamp>,
}
