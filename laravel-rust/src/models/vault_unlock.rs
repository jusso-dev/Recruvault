use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct VaultUnlock {
    pub id: Uuid,
    pub vault_key_id: Uuid,
    pub session_id: String,
    pub wrapped_crk: String,
    pub expires_at: Timestamp,
    #[default]
    pub created_at: Timestamp,
}
