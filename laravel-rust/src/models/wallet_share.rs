use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct WalletShare {
    pub id: Uuid,
    pub candidate_account_id: Uuid,
    pub submission_id: Uuid,
    pub wallet_item_id: Option<Uuid>,
    pub wallet_document_id: Option<Uuid>,
    pub org_id: Uuid,
    #[default]
    pub consented_at: Timestamp,
    pub revoked_at: Option<Timestamp>,
}
