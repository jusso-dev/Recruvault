use laravel::db::Json;
use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

#[model]
pub struct ApiKey {
    pub id: Uuid,
    pub org_id: Uuid,
    pub user_id: String,
    pub name: String,
    pub key_hash: String,
    pub prefix: String,
    pub last_used_at: Option<Timestamp>,
    pub revoked_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub scopes: Json<Vec<String>>,
    pub expires_at: Option<Timestamp>,
    pub vault_key_id: Option<Uuid>,
    pub wrapped_vault_key: Option<String>,
}
