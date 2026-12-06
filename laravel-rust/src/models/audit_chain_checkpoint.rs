use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct AuditChainCheckpoint {
    pub id: Uuid,
    pub chain_scope: String,
    pub verified_through_seq: i32,
    pub hash: String,
    #[default]
    pub updated_at: Timestamp,
}
