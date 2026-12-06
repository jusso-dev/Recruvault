use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct VaultRotation {
    pub id: Uuid,
    pub owner_type: String,
    pub owner_id: Uuid,
    pub from_version: i32,
    pub to_version: i32,
    #[default]
    pub state: String,
    #[default]
    pub rotated_count: i32,
    #[default]
    pub created_at: Timestamp,
    pub completed_at: Option<Timestamp>,
}
