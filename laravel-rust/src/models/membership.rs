use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::OrgRole;

#[model]
pub struct Membership {
    pub id: Uuid,
    pub org_id: Uuid,
    pub user_id: String,
    pub role: OrgRole,
    #[default]
    pub created_at: Timestamp,
}
