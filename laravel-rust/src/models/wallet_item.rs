use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct WalletItem {
    pub id: Uuid,
    pub candidate_account_id: Uuid,
    #[column("type")]
    pub kind: String,
    pub value_encrypted: String,
    pub dek_id: Uuid,
    #[default]
    pub verified: bool,
    #[default]
    pub updated_at: Timestamp,
}
