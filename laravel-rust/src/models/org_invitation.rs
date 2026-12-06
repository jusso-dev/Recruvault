use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::OrgRole;

#[model]
pub struct OrgInvitation {
    pub id: Uuid,
    pub org_id: Uuid,
    pub email: String,
    pub role: OrgRole,
    pub token_hash: String,
    pub invited_by: Option<String>,
    pub expires_at: Timestamp,
    pub accepted_at: Option<Timestamp>,
    pub accepted_by: Option<String>,
    pub revoked_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
}
